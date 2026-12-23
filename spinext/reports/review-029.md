# Review of design/029 (paints: gradients, and images at any scale)

Reviewed: `design/029-paints.md` (Status: In review, 532 lines) at `35536a6`, against
`spinext/steps/r029.md`, `research/spinext-gradients-findings.md` (GF), design/024, design/028 as
drafted today, design/022, design/023, `SPEC.md`, and the image code of `spinext-metal`,
`spinext-cpu` and `spinext-simd`. Reading and short Python calculations only; nothing built or
timed. Marks: [R] read at the place cited; [C] computed here; [I] inferred here. A bare line number
is the design's.

## (a) Verdict

**Sound idea, not ready: 6 must-fix, 9 should-fix.** "A gradient is a ramp image drawn through a
map" holds, and the map does give R50's bytes. Q1, Q4, Q5, Q6 and Q7 stand. Q2's pick should
change: the same bytes come from 32-bit words alone. After a revision that takes section (b) the
owner can be shown it, if it is also cut (section (d)).

## (b) Must fix

### M1. The kernel needs no 64-bit arithmetic; Q2 poses the wrong choice (54, 140-143, 337, 442-444)

**The range claimed is wrong.** "|U| ... may reach 2^60 [C, from the limits]". With |A|, |B| < 2^31,
|C| < 2^47, |ax| ≤ 2^20 (R7) and x < 8192: |n| ≤ 2,113,535, so |U| < 2^53.04 [C].

**What drives it past 32 bits is the origin, and the CPU can take that out.** The paint tables are
written every frame, so the CPU can restate each map about the surface's corner. With

    C' = C − 2·ax·A − 2·ay·B            (64-bit, on the CPU, once a paint)
    A = 2^16·Ah + Al, 0 ≤ Al < 2^16; B and C' likewise; n = 2x + 1, k = 2y + 1, both 1..16383

the kernel computes, exactly,

    P = Ah·n + Bh·k + Ch + ((Al·n + Bl·k + Cl) >> 16)

- The low sum is at most 2,147,385,345, below 2^31. Ah·n + Bh·k is within 2^30 [C].
- Ch alone can be too large. The CPU clamps it so that P stays in an `int`. A clamped P lies outside
  the source on the same side over the whole surface, where both texels are the edge texel and the
  weight changes nothing.
- Checked [C]: 360,000 values with A, B, C, ax, ay at and between their limits, both signs, every
  intermediate asserted to fit: what the colour step and radial's ±32767 clamp see never differs.
  Then 40,000 whole two-row colour evaluations, with maps of nearly no area and maps at the limits:
  0 bytes differ.

An image then costs 8 low 32-bit products a pixel, no `ulong`, no `mulhi`, no carry. The row stays
32 bytes (A, B, D, E, Ch, Cl, Fh, Fl). Linear needs 4 products.

**Why it matters.**
- Step n3 took the last per-pixel 64-bit arithmetic out of this kernel: Paris pans, `frame_wall`
  0.945 to 0.951, established (`gate-2026-12-22.md`, line 22) [R]. The design would put it back in
  the same loop. "`metal`'s kernels already use a 64-bit type for keys" (141) is true of a shift and
  a mask, not of products.
- GF section 2 says "No 64-bit integer type is needed"; the design departs from its basis unsaid.
- Under D-135's floor (Vulkan 1.3) 79% of report entries have `shaderInt64`, so a fifth lack it, not
  "about half", which is the figure with no floor (VF 3.1; D-135) [R]. With this form the row leaves
  the table of section 8 altogether.

**Proposed.** Section 1: "The rule is stated in exact integers. A renderer restates a map about the
surface's corner, once a paint a frame; the kernel then works in 32-bit words, with the same bytes."
Drop Q2, or keep it as one line. Add to p5's must-pass: the model asserts every intermediate's
range. p0 times this form (the 64-bit one beside it if wanted).

### M2. The limit of 16 texels a pixel refuses ordinary frames, whole (126-127, 28-29, 192-218, 276-281)

|A| < 2^31 means at most 16 texels a pixel. Past it the frame is in error, and R7 fails "the whole
frame". But the ramp is K texels long, so the limit is on K against length [C]:

| Ramp or image | Refused when shorter than |
|---|---|
| K = 101 | 6.3 px |
| K = 256 | 16 px |
| K = 4,096 (section 3's answer to uneven stops) | 256 px |
| An image 4,032 texels wide | 252 px |

So a button 200 px long with uneven stops, a 256-step gradient on a small icon, or a photograph
pinched small makes the screen's frame fail. The Summary says of the last that "the picture
shimmers". The same happens to any shape-fixed paint whose shape scales through zero (a card flip),
where the inverse does not exist, and in a deep zoom, where the shape's own origin passes R7's 2^20.

**Proposed.** (1) The ramp writer takes the drawn length L and keeps K − 1 ≤ 8·L: finer stops
cannot be seen. (2) Section 5 states the rounding function's result where no valid map exists
(singular, too small, origin too far): it returns none, and the layer draws one colour or nothing;
where only the origin is too far it moves the origin and puts the difference in C and F. (3) The
Summary and Q6 say "below one sixteenth the item is refused by the layer". (4) p2 tests a scale
animated through zero.

### M3. R37 as written cuts every map to a footprint; it is not in the list of rules to amend (9, 107-108, 484)

R37 today: "For an instance painted with an image (R50), the coverage is also 0 at every pixel
outside the paint's footprint" [R]. D-126 chose "with an image" so that it "will not cut a
gradient". In this design a gradient *is* an image, and so is a rotated photograph. With m = 0 the
footprint of a ramp is K × 1 pixels, so SPEC would blank the gradient.

The header lists R7, R8, R14, R38, R41, the note after R45, R46, R47; "What approval covers" permits
only "the rules the header names". R37 is missing, and R50's own opening ("A paint is ...") must
change too. The note after R45 gives the pixels that read a texel for the narrow paint only.

**Proposed.** Add R37 and R50's first sentences to the header. R37: "For an instance with a paint
that has no map, ...". Say that a paint with a map has m = 0, or it is an error, and where the map
errors stand in R7's order; both are contract, and p2 needs them.

### M4. The seams with design/028 are missing: a second extra kernel form, and a helper that goes silently wrong (240-251, 285-293, 370-375)

design/028 (drafted the same day) adds its own third form of `composite`, for texels read from a
bound texture (its section 5; D-131 item 3). The two collide:

1. **"The lowest form that covers it" is no longer a ladder.** A frame with a rotated outside image,
   or an outside image beside a gradient, needs both sets of blocks: up to five forms (plain; image;
   image + map; image + outside; all).
2. **Position and fetch must be separate.** Section 6 separates position from colour. State also
   that the texel load is one function, so that a map and an outside texture combine with no text
   of their own.
3. **`Paint::pixels_reading`** (design/028, section 4; step o1, which starts at approval) works from
   the `Paint`. With Q8's pick the map is in another list, so for a mapped paint it answers with the
   narrow footprint: too small, and stale pixels on screen.
4. design/028's list for OQ-69's comparison is image, version, source, origin, m, opaque: no map.

**Point 3 is a general hazard of Q8 (a).** Every function that takes a `Paint` alone treats a mapped
one as narrow, and nothing fails to compile. Those that cut to the footprint today [R]:
`painted_clip` (`spinext-cpu/src/image.rs:54`, used by the renderer and by `counters.rs:272`);
`Painted::footprint` (`spinext-simd/src/image.rs:84`, used at `compose.rs:152`, with a "bx lies
inside the footprint" contract on `composite_painted`); `footprint` in
`spinext-metal/src/model/image.rs:185`, used by `image_tables`.

**Proposed.** A table in section 4 of these places and what each does with a map; one method in
`spinext-core` that gives a paint's bounds from both lists, used by all of them; the ladder replaced
by "two independent sets of blocks, compiled on first use".

### M5. Sweep is called decided and is not designed; as described it has a pixel with no value (155-190, 261-263, 341, 365-367)

- **Undefined at its centre.** Where u = v = 0 the "one integer division" is 0 / 0. A centre on a
  pixel's centre hits it exactly. Yet section 4 says "Every kind here is defined at every pixel",
  and rests on it for letting a sweep hide what is below.
- **Radial's clamp cannot be reused.** Clamping u and v apart turns 21.8° into 45° at
  (100000, 40000) [C]. The design says the reduction is not written; so the rule is not written.
- **p0 times sweep and must match a Python reference, but the rule is p1's to write**, after p0
  starts. The order cannot be met.
- Approval would cover it: SPEC text, conformance and kernel for a rule nobody has seen.

**Proposed, either:** take sweep out of this approval, a later step with its own text (the simplest,
and Q3 already allows it); **or** write it now. One form that works [C]: for a sweep |A|, |B|, |D|,
|E| ≤ 2^24 and |C|, |F| ≤ 2^45 (its scale is free, so nothing is lost), then u and v always fit an
`int` and are never clamped; shift both right by max(0, bits(max(|u|, |v|)) − 16); q =
⌊min·2^15 / max⌋, whose numerator is below 2^31; a = 0 at u = v = 0; result modulo 2^16. With GF's
polynomial the worst error over 200,000 points is 1.51 units, all in 32-bit words.

### M6. The two figures "not found" were never measured, and this design's speed bar stands on them (233-249, 354, 365-367, 384, 505-506)

design/024's predictions 4 (image form within 1.05 of the plain form) and 9 (an image pixel within
1.5 of a fill) were a must-pass of its step i5. I looked where the author did and further. The hook
made for prediction 4, `force_image_form` ("Prediction 4 is measured so"), has no caller on
`spinext`, `spinext-opaque`, `spinext-i6`, `spinext-clock` or `spinext-demo` [R]; `reports/data`
has no image run; PROGRESS records the merge of i5 with test counts only. So: not measured, as far
as this tree shows.

It matters here because the paints form is judged at 1.05 *of the image form*, itself allowed 1.05
over the plain one: together 1.10 of today's kernel, with neither factor known.

**Proposed.** Say "not measured" in the text and to the owner. p0 times plain, image and paints
forms on Paris and Tiger, alternated, and reports both ratios; and adds the image at m = 0 *in the
paints form*, since one gradient puts every image of the frame on it (247).

## (c) Should fix

**S1. Error figures that hold only for the case tried** (37-38, 135-138, 176-178, 204-207, 387).
- "0.53 on a 256-texel ramp" uses 0 to 255, where each of the 256 texels is a whole level. With
  random end colours: 0.92 for radial, 0.90 linear [C].
- "17 hold the straight form within a quarter level" leaves out the texels' own rounding: a plain
  two-stop ramp of 17 texels is already off by up to 0.98 [C].
- "Within one level" on a grid: 0.99 seen over 60,000 samples a grid [C]; the bound is 0.5 + 0.5 +
  0.06. Write "within about one level".
- Position "within 0.65 of a unit over surfaces of 8192" needs the origin on or near the surface. At
  R7's origin limit A's rounding costs 32 units, 2 levels on a two-texel ramp [C]; a shape-fixed
  gradient on a long scrolled page goes that way. So prediction 7 is false as written. Add: "with
  the origin within 8192 of the pixel".

**S2. Long, shallow gradients: say what a ramp does to the bands** (192-218). K = 2 is right: 10 to
30 over 2,000 px gives bands of exactly 100 px. The error with more texels stays under a level, but
the bands become uneven, which the eye may see sooner than an offset [I]. Band widths [C]:

| Ramp over 2,000 px | Ideal | K = 17 | K = 101 | K = 256 |
|---|---|---|---|---|
| 10 to 30 | 100 | 63 to 125 | 100 | 94 to 102 |
| 20 to 60 | 50 | 41 to 63 | 40 to 60 | 47 to 54 |
| 16 to 27 | 182 | 125 to 250 | 180 to 200 | 180 to 188 |

State the writer's rule: the smallest K whose grid holds the stops, two stops always K = 2. Put a
straight-alpha or Oklab dark gradient (many texels) beside Q4's dither when it is judged by eye. The
cure, if one is wanted, is a deeper ramp image, which section 6 leaves open.

**S3. The ramp cache does not add up; animated stops have no cost** (197-203, 292).
- "Keyed by the stops" against "the writer picks K" from the gradient's length: the key needs K, and
  a zoom would remake ramps every frame unless K moves in steps (powers of two, say).
- "A row in use is never rewritten": when is a row free again? By a completed value, by frames, or
  when no kept item names it? The reason should be given too: design/024's O3 already makes a
  rewrite safe; the rule is for damage.
- An atlas has a fixed size. What happens when it fills (a second image; eviction)?
- Cost, to be stated: 8 bytes a changed gradient at K = 2, 1 KB at 256, 16 KB at 4,096, a frame.
  The atlas is named by every frame in flight, so every upload takes the staged path; one dispatch
  for all. One new ramp raises the whole atlas's version in design/028's sense.

**S4. What "unchanged" has to be shown on** (228-246, 359). Checked and achievable, but:
- No hash of the *image* form is stored today; `tests/image_sources/mod.rs` holds the plain ones
  only [R]. The step stores one first, and after D-130's step lands, which edits these files.
- The map rows need a count for the kernel's clamp and a place. The natural word is `ImageHead.pad`.
  *Renaming* it, or `PaintRow.pad`, changes the generated struct and so the image form's hash. Say
  that both keep their names.
- The new blocks must lie inside the image blocks, or the plain form's strip leaves them in.
- `tests/model_images.rs:374` has an `ImageTables` literal; a new field there breaks a file that
  the approval list does not name.

**S5. The kernel rule is not mentioned** (389-401). On this machine the Metal compiler gives wrong
integer results in some kernels, one case on negative coordinates only (`steps/pt0k.md`, last
section; `reports/pt0k2/standalone/REPORT.md`) [R]. New arithmetic on negative positions, a root and
a division past 2^24 is that territory. Add to p0 and p5: no real call, no reciprocal by `mulhi`,
each kind dispatched twice on realistic input with negative coordinates and compared with the CPU.

**S6. A measurement the design has and does not use** (42-47). Probe i0 timed R50 at m = 0 (one
load) and m = 3 (four loads and all the weights): 330.9 against 333.1 us at 1280 × 800 [M,
`image-probe.md`]. So on that GPU the filter was nearly free. The unknown is the position
arithmetic. (At m = 3 texels repeat across pixels; a shrinking map touches more memory, so p0 should
have one map at 2 texels a pixel. Its list has none that shrinks.)

**S7. design/022's step e7** (151-153, "this map with the identity"). True at m = 0 only. A blur's
image at m ≥ 1 slides under the *narrow* map with the fraction added. And a sharp image resampled at
half a pixel softens; e7 has its own test for that (2/255). One sentence.

**S8. Steps.** "Each step waits for the one before" (347) and "p1 to p4 ... may run beside" p0 (349)
disagree. The must-pass "every existing test unchanged but for the `Frame` literals": the literals
that need the line are seven (`scene.rs`, core's `frame.rs`, `demo_clip.rs`, `frame_oracle.rs`
twice, the demo's `frame.rs` and `clip.rs`), not 18; the count of 18 takes in types and parameters.

**S9. design/023.** One sentence is right (258-260). Add which path p5 builds on if per-tile is
adopted before p5: its blend is another kernel file, so "both hashes" would be of other files.

## (d) Length, and what to cut

Too long for one sitting: 532 lines, nine questions, each asked in the first table, argued in a
section and asked again at the end. It can be about 330:

- **Questions** (435-476): keep the first table; keep long forms for Q3, Q4, Q6 and Q7 only. Q2 goes
  (M1). Q1, Q8 and Q9 are the author's to pick and say in a line; Q5 joins Q3.
- **Section 6** (299-320): two points matter (position apart from colour; the cut to alpha and the
  opaque word belong to R5's images). The other four follow.
- **Section 2's sweep**, if M5's first way is taken; section 7 to three lines; "Not checked here"
  merged with "Not known".
- **Add near the top** what the owner will want and must now assemble: what a gradient costs in
  memory and a frame; what a client must supply for a photograph; what is refused.

## (e) Checked and found right

- **The narrow map gives R50's bytes** [C]: by algebra, U = 2^(27−m)·nx, so P = 2^(11−m)·nx, whole
  for m ≤ 8, and the weights scale by 2^(11−m); then 40,000 cases on one axis and 10,000 whole
  two-axis pixels with origins to ±2^20: 0 differ.
- **The colour step fits unsigned 32 bits**: 255·2^24 + 2^23 = 4,286,578,688; no overflow in any
  case tried. 65535·2^24 does not fit, as section 6 says.
- **A one-row source makes the vertical weight vanish exactly** (the two vertical weights sum to
  4096, a common factor of the numerator and the divisor).
- **Two stops, K = 2:** 0.56 level linear over random colours; radial 0.58 at radii 2 to 5,200 and
  0.57 to 60,000 [C].
- **The root** [C]: u² + v² ≤ 2·32767² and (t + 1)² are below 2^31; a single-precision start is off
  by at most 1. The saturation at ±32767 cannot change a pixel inside the circle.
- **Maps with nearly no area** (all four coefficients 0 or 1) are valid and give a constant or slow
  ramp; nothing divides.
- **P9 for maps, opaque in and opaque out, monotone** along an interval: they follow from the form.
- **Nothing before `composite` reads a paint.** `place.metal`'s solid test reads the instance's
  opacity, the alpha of its colour word and its clip (229, 237); `segment` reads none; `composite`
  reads the row in one marked block (467-477). Bits 0 to 3, 8 and 9 of `form` are taken; four for a
  kind and one for dither are free; `pad` is written 0 [R].
- **A map row of 32 bytes; 64 bytes a paint a frame.**
- **Fixed to the surface (Q7)** agrees with R50 and OQ-69; the renderer needs no offset.
- **The rule for ramps in an atlas**: the source rectangle's clamp does keep neighbours out.
- **D-103's table** covers what is assumed; its last row's stop is real (`make_pipeline` panics).

Not checked: the angle against GF's own text; D-130's branch line by line; any kernel or timing;
Vello's and Forma's capability claims.

---

# Second reading (2026-12-23)

Read: the revised design/029 (401 lines, `ea08ade`) against (b)'s six items only, and design/028
as its writer has it in the tree now (472 lines). Python only.

**Verdict: ready for the owner after one fix, N1, a sentence or two. N2 to N4 are small.** All six
must-fix items are met.

| Item | State |
|---|---|
| M1, 32-bit form | **Met.** Checked afresh, below |
| M2, small and flat maps | **Met.** The layer's function returns a constant map where none exists; K is bounded by the drawn length, so a ramp cannot pass the limit; p2 tests a scale through zero |
| M3, the rules amended | **Met.** R37 and R50's opening are in the header and in section 1. One error is missing: N3 |
| M4, design/028 | **Met on this side**; the two documents disagree in two places: N2 |
| M5, sweep | **Met.** No step, prediction, capability or approval names it; a kind value and a list of what it needs remain |
| M6, predictions 4 and 9 | **Met.** "Not measured either, so no bar here rests on them"; p0's bars are against a fill, the same image at m = 0, and the plain form |

**The 32-bit form at the limits** [C]. A new program, with the clamp as section 1 now words it: the
true least and greatest P over the surface's four corners; Ch is moved only where all of them lie
outside the source on one side. Two versions were tried: moved to just outside, and moved only as
far as |P| < 2^31 asks. 840,000 values over 120,000 maps: coefficients at ±(2^31 − 1), 0, ±1, 2^30
and beside 2^16; origins at ±2^20; C at its limits, and chosen so that a corner falls within 3 units
of an edge of the source or of ±2^31; sources of 1, 2, 257 and 8,192 texels. 75,129 maps were moved.
The low sum, the high sum and |P| < 2^31 held everywhere, and what the colour step and radial's
clamp see never differed. Ch itself may pass 32 bits before the sum does, so the kernel's additions
must wrap (`uint`), as `composite` does elsewhere. One clause in section 1 would say so.

## Must fix

**N1. The new rule for K breaks hard stops, and worsens close ones** (section 3, "K."). "The
smallest K whose grid holds the stops":
- A hard stop at one half (offsets 0, 1/2, 1/2, 1) lies on the grid of K = 3. One texel cannot hold
  two colours, so the sharp edge becomes a smooth ramp: over 2,000 px, 996 pixels lie between the
  two colours [C]. At the cap of 257 it is 8 pixels, a visibly soft edge; at K = 2,049 it is 1.
- The cap of 257 also applies to close uneven stops, for which GF gives 33 levels at K = 256, 11 at
  1,024 and 2.1 at 4,096 (nine stops, smallest gap 0.0012). The design quotes only the mild case,
  2.0. Q1 (c) cannot be judged without the other figure.

Proposed: "Where two stops share an offset, or no grid up to 257 holds them, K − 1 is the least
power of two not below the drawn length, at most 4,096 (16 KB)." It still moves only at octaves of
a zoom and stays far inside the 8 × bound. Quote GF's 33, 11 and 2.1. The Summary's "longer ramps
about one" level holds for stops on a grid only.

## Smaller

**N2. Where 029 and 028 disagree** (029 section 4; 028 section 5, "Forms, with design/029", and its
calls):

| | 029 | 028 |
|---|---|---|
| Forms | two independent sets of blocks, up to five forms | a ladder of four: plain, image, paints, outside; the outside form holds every block |
| Compiled | "the others at first use" | the outside form by `enable_outside_images`, "never inside a frame" |

Either split works; one text must win. The ladder is one compile fewer and makes a frame with an
outside image carry the map code too. On the second row 028 is right: first use inside a frame is
the hitch design/024 avoided by compiling at start. 029 should say when, outside a frame, its form
is compiled. The name differs as well ("map form", "paints form"). 028's bound is 1.05 of the form
below it, 029's 1.05 of the plain form; the later step should use the stricter.

**Damage helpers agree**: `pixels_reading` is 028's and is not defined for a mapped paint; the
mapped paint's helper is 029's and answers with the instance's box; versions that say where are in
028's section 4, as 029's section 5 asks.

**N3. Errors of `Frame::maps`.** Section 1 orders the errors of a map's numbers, not of the list: an
entry that names an instance with no paint, one out of order, or two for one instance. State them
beside R14's, since p2 builds them.

**N4. "Keeps the origin on the surface, putting the difference in C and F"** (section 5). Rounding C
afresh as a shape slides off the left or top edge can change a byte of a gradient that only moved by
whole pixels: 6 of 40,000 pixels in a trial, each by the rounding alone [C]. Harmless, since such a
shape is redrawn; but say that whole-pixel moves are exact only while the origin itself moves. And
"K − 1 halved" needs "rounded up": 25 has no half.
