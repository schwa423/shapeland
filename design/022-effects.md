# 022 — Effects on scene-graph nodes
Status: Approved (2026-12-22); amended 2026-12-22 (blur scale, coverage shares, 16-bit scratch, D-114); amended by [design/035](035-effects-cost.md) (cost is reported, not limited, D-155)
Answers: OQ-11 (the taxonomy becomes four sorts, each with its own
mechanism). Answers in part OQ-8 (how a subtree is made into pixels for
a node's effect; Vello's own filters are not relied on) and OQ-50 (which
tier each kind falls in). Fixes the geometry, key and damage of the
2.5D plan's projected shadow and leaves the lighting model with OQ-10,
OQ-26 and OQ-27. Basis: D-107. Raises OQ-51 to OQ-54.

## Summary

**A node carries group opacity and a path clip as plain properties, and
at most one effect of a closed list of kinds. Opacity and clip are
meaning and are always drawn. An effect is decoration: the server may
draw its unmodified input instead. Chains are nested nodes, to depth 4°
across sessions. A shadow of a known shape is not an effect but content,
`ShapeShadow`, which needs no pixels of any subtree. Everything but
opacity and clip is computed around the renderer, which is asked for two
generic things: render a fragment of the scene into a target, and draw
an image as an item in z-order. An effect keeps its input and its output
separately, in its own grid; each records what it read and the damage
since, and is never drawn stale. Backdrop blur is specified, sits
behind a stronger gate, and is built last. An embedded app has the
effects and bytes its embedder leaves or names for it, and no
backdrop blur unless granted.**

**Not built by this design: the 2.5D plan's projected shadow,** a
mask for one light made of the casters' outlines, sharp and possibly
far from its caster. Section 3 fixes its geometry, key and damage,
with tests, for OQ-10's design to start from. Nothing here draws it.

What a client sees: `opacity` and `clip` on any node; `ShapeShadow`
content (caster path, offset, sigma, colour); behind a gate,
`CreateEffect(kind)` and `SetNodeEffect`, `Blur` first; behind a
stronger gate, `BackdropBlur` on a clipped node. No output is
readable. Built first: two probes that settle costs (e1, e2), the
image item (its own design), then `ShapeShadow`, then `Blur`.

What it costs [C]. No time is predicted: none is measured on any GPU.
- A blur at rest or under animated opacity runs no pass. A whole-pixel
  move runs none unless it brings new content into view (a scroller
  does); a fractional move remakes it. A miss runs 3 passes with the
  input at the working scale, m + 3 at full size (section 4).
- A full-screen effect keeps about two display areas at sigma under
  5 px (20.7 MB at 1080 × 2400), about 1/32 of one at sigma 20 with
  the input at the working scale.
- **Tier 0 is not free of targets.** A `ShapeShadow` is a kept
  offscreen image, full size for a full-screen caster at sigma under
  5 px (2.6 MB). Animating its sigma, shape, scale or fractional
  position remakes it, in at most 4 passes a frame an atlas page.

Given up, to keep the image item narrow (whole-pixel offset, enlarged
by 2^m, never reduced): no kept image survives a fractional move or a
change of scale; effects under rotation or uneven scale fall back; a
soft projected shadow cannot be kept under a moving light. On Forma
(in Fuchsia a CPU renderer, nearest sampling, no image opacity)
outputs are enlarged and faded outside it; nested clips cost targets.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 How an output enters the z-order | a narrow image item; the frame is never split | 2 |
| Q2 Group opacity and nested shaped clips where the renderer lacks them | lowered by the scene layer to a target and an image | 2 |
| Q3 The shape shadow's form | content, drawn whole, placed by the client | 3a |
| Q4 Projected shadows | sharp; soft specified; neither built here | 3b, 3c |
| Q5 Limits | depth 4°; 16° effects, 4° backdrop regions and 6° display areas a display; an embedder is served first, its children split the rest | 1, 4 |
| Q6 Who learns of a fallback | nobody; a debug-only query | 1 |
| Q7 Scale of an effect's kept input | decided by e2 | 4 |
| Q8 May an embedded session's backdrop blur read its embedder's pixels | no, unless the embedder grants it on the viewport, and never further than the embedder's own reach | 6 |

## Terms

- **Fragment**: a subtree (a node and all beneath it, other sessions'
  content included) flattened for a render.
- **Effect space**: the grid an effect is computed in: the node's own
  axes, its origin on a whole pixel of the target it is drawn into, a
  unit (**texel**) of 2^m device pixels. **Working scale**: 2^-m, m =
  max(0, ⌊log2(sigma_device / 2.5)⌋): from sigma 2.5 px up, sigma is
  2.5 to 5 texels (e1 and e2: with 2 texels as the least, errors pass
  4/255 near sigma 8, 16, 32 and 64). One exception: a path caster of
  a `ShapeShadow` at sigma under 2.5 px uses half-pixel texels.
- **Reach**: ⌈3 sigma⌉, where a Gaussian is cut (findings 2.2).
  **Level two**: an effect's kept input. **Level one**: its output.
- **Image item**: an image drawn at a place in z-order. **Coverage
  image**: a one-channel one, drawn with a colour. **Fallback**:
  drawing an effect's unmodified input (for a shadow, nothing).
  **Tiler**: a tile-based phone GPU. **Display area**: a display's
  pixels at four bytes each.
- Marks: [F n] `research/effects-taxonomy-findings.md` by section; [R]
  read in the source named; [C] computed here; [I] inferred here; †
  as in the findings, not re-checked; **°** a threshold this design
  sets. SPEC is `spinext/SPEC.md`; BG is `plan/background.md`.

## Context

Every compositor on a trust line offers a closed set of effects or
less [F 6], and the common ones need no pixels of a subtree [F 5.1].
Spinext has two exactly: a group's opacity and clip, per pixel, with
no intermediate image (SPEC R13, R40, R48). The nearest precedent is
the Fuchsia Effects API in review [F 3.4, 4.2]. Two facts shape
this design and are not in the findings:

1. **Spinext cannot draw an image.** An instance is a raster with one
   colour (SPEC R12), and a render writes each damaged pixel from the
   background up, four bytes a pixel (SPEC R6, R44) [R]. An effect's
   output reaches the screen through a new kind of item, or by
   cutting the frame.
2. **Forma has no group and one clip** (section 2).

## Goals / Non-goals

Goals: the model on a node; where each kind is computed and what that
asks of the renderer abstraction; three shadows kept apart; retention
that is never stale; damage; backdrop blur specified; tiers for a
Vector API; steps whose first two settle a cost. Non-goals: any
projected shadow or lighting (OQ-10, OQ-26); effects inside a picture
[F 1]; blend modes, colour matrix, masks, inset shadows; the image
item's arithmetic (OQ-51); phone measurements.

## Design

### 1. The model on a node

**Conclusion: two properties, one optional effect, one fixed order.**

| On a node | Sort [F 1] | Always drawn | Gate |
|---|---|---|---|
| `opacity` (group); `clip` (a path, any shape) | local | yes | none |
| content `ShapeShadow` | shape known | no: may be left out | none |
| effect `Blur { sigma_x, sigma_y }` | neighbourhood | no: fallback | effects |
| effect `DropShadow` of the subtree; `ColourMatrix` | neighbourhood; local | no | effects; later |
| effect `BackdropBlur { sigma }` | backdrop-reading | no | backdrop |

- **Closed, one a node.** The kind is fixed when the effect is made;
  parameters are sticky and may be animated. A chain is nested nodes.
- **Order on one node, inside out:** children and content; the effect;
  the clip; the opacity; the transform (CSS's order [F 2] and the
  Effects API's [F 3.4]). The effect reads content past the clip's
  edge by the reach; its output is cut by the node's clip if it has
  one, and by the clips above it as Bounds says.
- **Sigma is in the node's own units**, an axis each. The first build
  honours effects under a translation and a uniform scale and falls
  back otherwise. A sigma under 0.3° texel of the target drawn into
  is drawn as the input (the Effects API uses 0.3 px); the picture
  may change by a level there.
- **Depth:** at most 4° effect nodes on a path from the root, across
  sessions; deeper ones fall back, innermost first. The Effects API
  allows 8 [F 3.4]; no usage evidence shows more than 2 [I, F 3.6].
- **Allowances.** A display has 16° effects, 4° backdrop regions and
  6° display areas of targets, held by the root session. A session's
  own effects are served first. What is left is split equally among
  its children that have effects or `ShapeShadow`s, slack passing on front-most child
  first, unless the embedder names shares on its viewports; named
  shares plus its own use never exceed what it holds. Backdrop
  regions pass only by name. One full-screen app in a shell that
  blurs nothing has it all; a session over its share loses only its
  own effects, front-most kept.
- **The fallback is the server's**, decided a frame and a node, from
  the scene alone and never from what happens to be kept, for: depth;
  an allowance; a transform not honoured; a capture that omits
  effects; a renderer with no image item. Opacity and clip never fall
  back (but see Q2 (b)). The owner is not told (Q6).
- **Bounds.** Blur: the *visible output* is the subtree's bounds
  grown by the reach, cut by the clips up to the enclosing effect and
  by the region that effect needs; with no enclosing effect, by every
  clip above, the viewport and the display. Level one is needed over
  it grown by one texel, for the enlargement's filter; level two over
  that grown by ⌈reach / 2^m⌉ texels. `ShapeShadow`: the caster's
  bounds moved by the offset, grown by the reach and a texel, whole,
  never cut to the view. `BackdropBlur`: section 6. Hit testing
  ignores all of them.
- **At a session boundary** an effect applies to every descendant,
  whoever owns it; the child cannot tell; nothing is readable back.

### 2. Where each kind is computed

**Conclusion: opacity and clip are scene structure and go to the
renderer where it has groups. Everything else is passes over images
outside it. The abstraction needs two generic calls.**

**A. Render a fragment into a target:** this list of items, at this
scale, writing exactly this damage, four channels. Spinext's
`Renderer::render(frame, tile, target)` is that call [R,
`spinext-core/src/renderer.rs`]; a scale other than 1 means the fills
are rasterized at it, as a zoom does. A coverage image or a mask is
made from a four-channel render whose alpha a later pass reads; A is
not asked for one channel. The M1 seam (`crates/render`) has the same
shape and no groups yet [R].

**B. Draw an image as an item**, inside groups and clips like any
instance. Not effect logic: every renderer in the study has an image
paint [F 3.1]. It comes in two strengths:

| | Any renderer | A capable one (Spinext, by OQ-51) |
|---|---|---|
| Placement | whole-pixel offset, one texel a pixel | the same, and enlarged by 2^m, m ≥ 0, linear filtering |
| Opacity; one channel with a colour | baked into the image | parameters of the item |

It is never reduced and never placed at a fraction. An image is
therefore made for the target it is drawn into: its key holds that
target's scale and its position's fraction on that target's grid, and
its texel is never finer than the target's. A `ShapeShadow` inside a
blur kept at 1/8 scale is made at 1/8. Where the renderer is not
capable, a pass outside it enlarges and fades the image first.

| Kind | Inside the renderer | Around it |
|---|---|---|
| Group opacity, clip | the group (SPEC R13) | nothing, where the renderer has groups |
| `ShapeShadow` | its coverage image (B) | one pass writes the image (3a) |
| `Blur`, `DropShadow` | the fragment (A); the output (B) | the blur passes |
| `BackdropBlur` | what is beneath, over the region (A); the output (B) | the blur passes |

**What Forma offers.** The first three rows from Forma's `src/lib.rs`,
`src/renderer/cpu.rs`, `src/buffer.rs` and Carnelian's
`src/render/generic/forma/composition.rs` [R]; the rest from the
reading of Forma's painter crate in `spinext/reports/review-022.md`,
M5: a reading, not a run. A port confirms nearest sampling and the
single clip slot with two small tests first.

| Need | Forma |
|---|---|
| A | `CpuRenderer::render` into the caller's bytes, four channels; one `crop` rectangle rounded out to 16 × 16 tiles; a per-buffer cache skips unchanged tiles. Its GPU renderer is not built in the Fuchsia tree: **there, Forma is a CPU renderer** |
| Group opacity | **none**: no group or isolation; opacity is a fill's alpha |
| Clip | `Func::Clip(n)` clips the layers at the next n order numbers marked `is_clipped`. **One clip slot: clips do not nest**, a second replaces the first, and a rectangular clip uses the slot too (the scene layer can cut a shaped path by a rectangle instead) |
| B | `Fill::Texture` reads one texel, **nearest only**; no opacity, tint or one-channel form; straight alpha in linear light, so a render cannot be fed back unconverted; an `Image` is an immutable copy at 8 bytes a pixel, new at every change. Carnelian's own fill has no texture |

So D-107's pick 2 (groups with opacity and clip cross the boundary)
holds for Spinext and fails for Forma on both counts. A renderer says
what it has (OQ-53). Where it lacks groups, the scene layer lowers to
A and B, a target drawn as an image, each group whose opacity is
below full and whose children may overlap, and each shaped clip
inside another. These are meaning: outside the depth, the counts and
the bytes, and unable to fail. There memory is bounded by the scene,
and "animated opacity runs no pass" does not hold (Q2).

**Crates.** A pure-logic crate, `shapeland-effects`, and a GPU crate
for the passes behind a trait it defines; both prototype-only. The
core learns one thing: a node may be a *fragment boundary*.

### 3. Shadows

**Conclusion: three mechanisms that share one primitive, the blurred
coverage of a known outline.**

| | Needs | Edge | Lands | Is | Built here |
|---|---|---|---|---|---|
| a. `ShapeShadow` | caster path, offset, sigma, colour | soft | by the caster | content | yes |
| b. Projected shadow | outlines, plane heights, a light | sharp | anywhere below, cut to each receiver | a mask for a light | no |
| c. The same, light with an area | as b, and the light's size | soft | as b | as b | no |
| d. Drop shadow of a subtree | the subtree's alpha | soft | by the subtree | an effect kind | later |

#### 3a. The soft shadow of a known shape

`ShapeShadow` draws colour × (the caster's coverage blurred by sigma),
moved by the offset. The client names the caster, as Core Animation's
shadow path does [F 3.5]. It is content (Q3): the client puts it on a
node beneath the card, and a group opacity over both fades card and
shadow as one [F 2.2]. It is drawn whole, under the caster too, so it
shows through a translucent card, where CSS cuts it out.

Mechanism: one coverage image at the working scale, in an atlas,
drawn by B.

- **Key:** the caster path's identity and revision; the 2 × 2 part of
  its transform; sigma; the fraction of (position + offset) on the
  grid of the target drawn into, and that target's scale. **Free:**
  colour, opacity, clips above, a move by whole pixels of that target.
  A slide that is not whole pixels remakes the image every frame.
- **Made by** one pass that evaluates the blurred coverage in closed
  form, for a rect or a rounded rect with equal corners (the forms
  Skia, Impeller and Vello evaluate [F 3.1]); otherwise by rasterizing
  the caster at the working scale (A) and two blur passes, 16-bit
  floats between them. At sigma under 2.5 px the render is in
  half-pixel texels, and each blur pass writes whole pixels along its
  own axis, the mean of two texels, so the kept image is never finer
  than a pixel (B never reduces) [I: e1 took the mean of four at the
  draw].
- **Passes do not grow with the number of shadows**, a rule of this
  design: the closed-form images remade in a frame are written by one
  pass an atlas page, the path casters by one render and two blur
  passes a page. Pages are bounded by the session's bytes. The image
  is whole, so a caster far larger than the display may exceed them
  and be left out.
- **Size** [C]: a 400 × 300 caster at sigma 8 has m = 1 and an image
  of 224 × 174 texels, one more each way at a fraction: at most 39,375
  bytes.

#### 3b. The projected shadow of the 2.5D plan

Not an effect, not a blur, and not built here. Planes are taken to be
drawn without perspective, so a point of a plane is a screen position;
with a camera, each plane is mapped to the screen before "damage"
below. Let the light be at height L above the point ℓ, the caster's
plane at h_c, the receiver's at h_r, h_r < h_c < L. A point p of the
caster's outline lands on the receiver at

    q = s·p + (1 − s)·ℓ,    s = (L − h_r) / (L − h_c) > 1    [C]

the outline scaled by s about the point under the light: sharp,
possibly far from the caster, a different size on each receiver
height.

- **A shadow mask:** for one light and one receiver height, the
  coverage of the projected outlines of every caster above it. Made
  of fills through A (the alpha of the render), never from pixels.
  Each caster is its own opaque fill, so overlapping casters union
  whatever their winding; a caster cut by an ancestor's clip casts
  its cut shape. s has no limit as h_c nears L, so an outline is cut
  to the receivers' bounds before it is rasterized (SPEC R7).
- **Cut to the receiver:** each receiver uses the mask under its own
  background shape as a clip (SPEC R48); a shadow across several
  receivers is one outline at one scale a height. Planes at different
  heights give masks at different scales, and the light kept is the
  product of what each lets through: exact for a point light except
  at a pixel two edges cross (a quarter at most, as SPEC R48's note).
- **Key:** the outline's revision, the caster plane's 2 × 2, s, the
  fraction of the landing position. A raster is placed at whole
  pixels only (SPEC R11, R12):

| Change | Shadow | A kept raster |
|---|---|---|
| Light moves sideways by Δ | moves by (1 − s)·Δ, different for each pair of heights | reused only if that is whole pixels |
| Caster moves sideways by Δ | moves by s·Δ | the same: a whole-pixel drag is not a whole-pixel shadow move |
| Light, caster or receiver changes height | changes scale | never reused |

  The rule is to rasterize the outline again on such a frame: one
  simple fill a caster, a receiver height and a light. Not measured.
- **Damage:** the old landing and the new, s·(caster bounds) +
  (1 − s)·ℓ, cut to each receiver's shape, for every height below. A
  moving light damages nothing by the caster; a moving caster damages
  its own old and new bounds as well. OQ-27's candidate (A), concrete.

**Left with OQ-10, OQ-26, OQ-27:** the lighting model; where masks
are sampled; skipping shading in shadowed tiles; the damage of the
*shading* when a light moves, which changes every lit pixel [I].

#### 3c. A cheap way to better than sharp

**There is one, and for parallel planes it is exact.** Give the light
a shape A in the plane z = L, uniformly bright. From a receiver point
q, the light point ℓ + a is hidden where the sharp shadow H of 3b
covers q + k·a, with k = (h_c − h_r) / (L − h_c) = s − 1 [C]. So

    S(q) = (1/|A|) ∫_A H(q + k·a) da

the sharp shadow averaged over the light's shape scaled by k (and
mirrored, for a shape that is not symmetric). For a Gaussian light of
width sigma_L it is a blur of sigma k·sigma_L: one width a caster
plane and a receiver height. For a round light the penumbra is the
same width along every edge.

| Case | Verdict [C] |
|---|---|
| One caster plane, any number of casters, one receiver height | exact for the fraction of the light seen |
| n caster planes above one receiver | the product is wrong only where penumbrae of different planes overlap: by up to 1/4 for two, 0.38 for three, 0.47 for four. Too dark where the casters hide the same part of the light, too light where they hide different parts |
| A caster that also receives | only adds pairs: P planes need P(P − 1)/2 blurs a light |
| A disc light as a Gaussian of sigma R/2 | off by about 0.04 of full light along an edge |

Published by Soler and Sillion (SIGGRAPH 1998); only the abstract was
seen, in search summaries. The geometry stands on its own.

**Shared with 3a:** all but the transform: the outline scaled by s,
moved by (1 − s)·ℓ, blurred by k·sigma_L; a rounded rect takes the
closed form. **Cost:** one coverage image a pair of heights and a
light, remade, B being narrow, whenever the light or a caster moves
by a fraction of a pixel, as the sharp raster is: no cheaper to keep.

### 4. Retention

**Conclusion: two levels an effect, both in effect space, under one
rule. Nothing is shown late.**

**The rule.** A kept level records everything it read: the content,
as the scene revision it was made at; the region it covers, with the
filter's texel margin; and for a backdrop its root, its grant, its
clip and the order of what is beneath. From the moment it is made it
accumulates damage against that content, whether or not the effect
is drawn and whether or not the level below it is still held. It is
used only where what it recorded is what this frame would read, the
needed region lies inside the recorded one, and no damage is pending
there. Everything else is computed in the frame, as damage.

| | Level two: the input | Level one: the output |
|---|---|---|
| Holds | the fragment as pixels, in tiles of effect space | the result, same grid |
| Key | effect node; display or capture; the 2 × 2 part of its transform; its position's fraction on, and the scale of, the target drawn into; its own scale | level two's key; kind and parameters |
| Accumulates | damage inside the subtree | the same damage, grown as section 5 with the parameters and scale it was made with |
| Needed in a frame | level one's region grown by ⌈reach / 2^m⌉ texels | the visible output grown by one texel |

Five stale cases it excludes, each a test of e4:

- **A parameter that returns.** Made at sigma 20, hidden, sigma 5, an
  edit, sigma 20 again: the edit was grown for sigma 20.
- **Hidden and changed.** Damage arrives at both levels every frame
  (hidden, scrolled off, at opacity 0, fallen back). A level whose
  pending damage passes half its region is dropped; dropping level
  two leaves level one's damage, so its return is a miss.
- **Nested, cut, then scrolled.** An inner output is recorded over
  the region its enclosing effect needs, not over outer clips or the
  display, so nothing scrolls into view unmade yet marked made.
- **Fallback toggling** changes what the frame draws: the visible
  output is damaged where the effect lands, on the display or in an
  enclosing level two.
- **A backdrop's root, grant, clip or order changing** is a change of
  what it read: a miss. An ancestor's opacity leaving full makes a
  new root, so for a backdrop it is not free.

Free, by the same rule: opacity, but for that case; a whole-pixel
move or clip change while the needed region stays inside the recorded
one (a scrolling blur renders the strip that comes into view).

Keys are derived from what a pass reads, never from a hand-kept list
or a pointer [F 4.1]. The Effects API compares snapshots by pointer
and keeps outputs in screen space, so a move, or a radius changed by
the session that owns the content, redoes everything [F 4.2]; here a
move redoes what comes into view and a radius redoes level one.

**The scale of level two (Q7) is left to e2.**

| | (A) full size, then halved | (B) rasterized at the working scale |
|---|---|---|
| Passes on a miss | 1 + m + 2 | 1 + 2 |
| Passes when sigma alone changes, same m, reach inside the region | m + 2: the halvings are not kept | 2 |
| New rasters | none: the frame's own | every fill of the fragment, at each new m; whole-pixel clip rectangles and offsets (SPEC R12) are not whole at 2^-m, so they become path clips, and repeated glyphs need new phases |
| Kept, full screen at 1080 × 2400 [C] | 10.4 MB + 10.4 MB / 4^m | 2 × 10.4 MB / 4^m |
| Risk | the pass count on a tiler | thin strokes and small text at 1/8 scale [F 5.1]; banding when 8 bits are enlarged 8 times or more |

**Memory, counted as if everything missed.** An effect is charged,
from the scene alone, both levels over their needed regions and its
scratch: the first blur direction (one level one) and, under (A), the
halvings (under a third of level two's texels), both in 16-bit
floats, so twice the bytes a texel. A display's effects, scratch
and coverage images share 6° display areas (62 MB at 1080 × 2400,
185 MB at 3456 × 2234), divided as section 1 says. An effect that
fits is drawn every frame, hit or miss; one that does not falls
back, decided from the outside in. Levels of an effect that is not drawn are held only while
bytes are free, least recently drawn dropped first. The count bounds
a frame at 16 × (m + 3) passes.

### 5. Damage

**Conclusion: an effect is the one place where a pixel depends on its
neighbours, so damage grows there, by a rule stated in texels, in the
scene layer, before the renderer sees a rectangle.**

For damage d inside a blur kept at 2^-m:

1. T(d): the texels of level two that d touches (under (A), of the
   halved image; under (B), d is taken from the fragment as laid out
   at the working scale).
2. Level one changes in T(d) grown by ⌈reach / 2^m⌉ texels.
3. Screen damage: those texels' pixels, grown by half a texel for the
   filter of the enlargement (nothing at m = 0), rounded out to
   pixels, cut by the clips.

"d grown by the reach" alone is too small: at sigma 20 a one-pixel
change reaches 8 px further one way and 15 the other [C].

| Change | Recomputed | Damage on screen |
|---|---|---|
| Content inside a blur | steps 1 and 2 | step 3 |
| A blur's parameter | section 4's table | the visible output, old and new |
| Opacity on or above the node | nothing | the visible output |
| Clip change, whole-pixel move | what comes into view | the visible output, old and new |
| An effect or a `ShapeShadow` starts or stops being drawn | section 4 | the visible output, or the shadow's bounds |
| `ShapeShadow` colour, opacity, whole-pixel move | nothing | its bounds, old and new |
| `ShapeShadow` sigma, caster, scale, fractional move | its coverage image | its bounds, old and new |
| Beneath a backdrop region, or the region moves | section 6 | section 6 |

- Nested effects apply the rule once a level, innermost first. e2
  measures it against redoing a whole effect, as the Effects API does.
- **With the damage-tracked swapchain** (design/001): the rectangles
  above are ordinary damage and blit-forward is unchanged. Effect
  targets are not swapchain images: one copy each, with their own
  pending damage. Neighbours are read between render calls.

### 6. Backdrop blur

**Conclusion: specified so nothing precludes it; built last, after
e8's measurement.**

- **Shape.** `BackdropBlur { sigma }` on a node with a clip, which is
  the region; without one the call is an error. It blurs what is
  drawn beneath the node and draws the node's subtree over that.
- **What "beneath" is.** Everything earlier in z-order, up to the
  nearest enclosing *backdrop root*: a node with an effect, a group
  with opacity below full, a lifted plane, or the session's own root.
  A clip does not make one. A group is one because a list cut inside
  a half-opaque group has no other defined result; the price is that
  a glass panel loses its wide backdrop while its window fades. **An
  embedded session's backdrop stops at its own root unless its
  embedder grants more on the viewport** (Q8), the findings' rule
  [F 5.4]: the embedder and the siblings it placed agreed to nothing,
  and frame timing is a channel (OQ-54). A grant reaches no further
  than the embedder's own backdrop may. Across planes a backdrop
  reads lit output and belongs to lighting [F 5.5].
- **Gate:** its own, stronger than the effects gate. **Allowance:**
  section 1. Fixed-cost kernels only. **Fallback:** the node's
  content over the sharp backdrop; a client must stay legible so.
- **The split.** The items beneath, up to the root, are rendered a
  second time into a target over the region grown by the reach (A),
  blurred, and drawn at the node's place (B). The frame itself is
  rendered once and may skip what the image hides only where the
  image and the clip are both fully opaque (SPEC R41).
- **Retention and damage.** Section 4's rule, with "beneath the node,
  within the region grown by the reach" for "inside the subtree"; the
  node's own content does not count. A reorder that puts an item
  beneath is damage beneath. Damage grows by section 5's rule, within
  the region. A move, even by whole pixels, is a miss. Under
  scrolling content it is never a hit [F 5.2]. Stale reuse is not
  offered (D-107, pick 5).

### 7. Fit with a Vector API behind a gate

For OQ-50; the Effects API's planning notes only as the findings give
them [F 3.4, 6].

| Tier | Holds | A client in it can cause |
|---|---|---|
| 0, every vector session | pictures, group opacity, path clips, `ShapeShadow` | kept one-channel images, within its byte share, full size at small sigma; at most 4 passes a frame an atlas page for shadows remade; on a renderer without groups, targets for opacity and nested clips |
| 1, gated as the Effects API is | `Blur`; later `DropShadow`, `ColourMatrix` | targets and passes within depth, count and bytes; droppable |
| 2, a stronger gate | `BackdropBlur` | a second render of what is beneath a region |
| None | projected shadows | they follow from heights and lights |

### 8. What is assumed of Metal or of Apple GPUs (D-103)

| Assumption | On Vulkan and tilers |
|---|---|
| A dependent pass is cheap enough that 3 on a miss is fine | not known: no source has the time of a second pass in a frame on a phone; a frame's fixed cost is about 50 µs on a Mali, 94 µs on a PowerVR, neither a bound [F 1.2 †]. Hence a constant count, and 0 on a hit |
| A compute dispatch may sit between render passes at no cost | not known [F 7.2, A3]; Spinext's composite is compute |

Every time measured in the steps is of Metal on one Apple GPU. What
e1 and e2 decide from times is provisional for any other platform.

## Steps

e1 and e2 are probes in a research directory, never merged. Each
step waits for the one before; a failed must-pass stops for the owner.

| Step | What | Must pass | Decides, and the number that changes it |
|---|---|---|---|
| e1 | `ShapeShadow` three ways (findings M3) at sigma 4, 8, 20: kept coverage image; closed form at every draw; nine-patch. The working-scale blur at m ≥ 1 uses sigma_t² = (sigma / 2^m)² − s, with s = 1/6 + 1/(12·4^m) texel² for the filter and, for a path caster only, 1/12 more for the texel's area | the kept image, both closed-form and path casters, within 4/255° of a blur computed in f64; another way over that is reported as failing and is out | the form tier 0 ships. If a path caster's 400 × 300 image costs over 0.5 ms°, animated sigma or shape on a path caster is refused in tier 0. If the closed form at every draw is over 2×° faster than the kept image, OQ-52 goes to the owner |
| e2 | Blur input two ways at sigma 5, 10, 20, 80 (M1), a one-glyph change beneath (M2), on text, thin strokes and a smooth ramp | at least one way within 4/255° of a Gaussian of the full-size render at every sigma, with no step on the ramp more than 1 level° above the reference's | Q7: (B) for m ≥ 2 if 1.5×° faster on a miss and passing; else (A). m is capped at the largest that passes the ramp. Section 5's rule is kept if 2×° faster than redoing the effect on the glyph change |
| e3 | The image item: a design for the abstraction and Spinext (OQ-51) | approved under D-1 | exact in SPEC's sense, or to a tolerance |
| e4 | `shapeland-effects` as pure logic, with 3b's and 3c's geometry | P5 to P7; section 5's rule against brute force at m = 0 to 5; section 4's five stale cases, each as a sequence that is stale without the rule; shares never summing past an allowance; no graphics dependency | nothing |
| e5 | `ShapeShadow` in the Spinext demo, on e3 | P3, P8 | |
| e6 | `Blur` with two levels in the demo | P1, P2, P4, P8 | |
| e7 | Kept output under scripted animation (M6): fade, whole-pixel slide, slide under a clip, fractional slide, radius change | hits and misses exactly as section 4 says | whether OQ-51 is asked for placement at a fraction: if a fractional slide's remake costs over 1 ms° a frame, and resampling instead changes no pixel between frames by over 2/255° more than the reference does |
| e8 | Backdrop: one frame as two renders against one (M4), then the kind | the cost a region reported; P8 with the kind | the count: 1° in place of 4° if a region of a quarter of the display costs over 1 ms° |

## Predictions

| # | Prediction | False if |
|---|---|---|
| P1 | A blur miss runs 3 passes under (B), m + 3 under (A). A change of sigma alone, with m unchanged and the needed region inside the valid one, runs 2 under (B), m + 2 under (A) | a counter shows more |
| P2 | A blurred subtree at rest, under animated opacity, or moved by whole pixels with its needed region inside its valid one, runs 0 passes and renders 0 fragment tiles | any is counted |
| P3 | A `ShapeShadow` runs 0 passes under animated colour, opacity or a whole-pixel move; those remade in one frame run at most 4 passes an atlas page; the image of a 400 × 300 caster at sigma 8 is at most 39,375 bytes | a counter or a size shows more |
| P4 | With V an effect's visible output in texels, level one keeps at most V grown by 1 texel, level two at most V grown by ⌈reach / 2^m⌉ + 1 (under (A), that region at full size), each rounded out to tiles of 16 texels, 4 bytes a texel; scratch is at most one more level one, plus under (A) a third of level two, in texels of 8 bytes | a target is larger |
| P5 | The projected outline equals the points where rays from the light through the caster's outline meet the receiver's plane; a sideways move Δ of the light moves it by (1 − s)·Δ | a property test finds a counterexample beyond f64 rounding |
| P6 | For casters on one plane and a penumbra of at most 32 px, 3c's average differs from 32 × 32 point lights over the same light by under 2/255° at every pixel, both averaged over the pixel's area | a pixel differs by more |
| P7 | For two caster planes, same penumbra limit, the product differs from that reference by at most 64/255 + 2/255°, and by under 2/255° where fewer than two penumbrae cover the pixel | either bound is passed |
| P8 | A frame drawn from kept targets is byte-equal to the same frame with every kept target dropped first, on one renderer and one GPU, over random sequences that include: edits inside; hide and show; scroll under a clip; clip and sigma changes; allowance pressure that makes a nested and a top-level effect fall back and return; a backdrop's root, grant, clip and order beneath; a capture | any byte differs |

## Testing plan

- **Pure logic:** order, bounds, depth and shares by example; e4's
  must-pass list. **Never stale:** P8. **Pixels:** each kind against
  a CPU reference in f64; the fallback byte-equal to no effect.
- **Counters** an effect: passes, fragment tiles, target bytes. New
  tooling: the reference blur; a ray-casting area-light sampler.

## Portability notes

- **Core-portable:** opacity and clip as node properties; the fragment
  boundary and damage growth by an outset. The core names no kind.
  **Prototype-only:** everything else here.
- **Forma unmodified,** at a price (section 2): outputs are enlarged,
  faded and converted outside it, on the CPU, at each change; group
  opacity and nested shaped clips cost targets. Carnelian has no
  image item: every effect falls back and the port takes Q2 (b).

## Alternatives considered

- **A graph or client shaders on nodes** (C, D): pass counts set by
  the client, no trust story [F 6]. In pictures, later.
- **A wider image item** (any translation and scale): a larger SPEC
  change, inexact resampling; nothing first built needs it (e7).

## Open questions introduced

- **OQ-51 — An image item in the abstraction and in Spinext:** exact
  or to a tolerance; SPEC R12 and R40; atlases; whether e7 widens it.
- **OQ-52 — May a closed-form coverage function be a paint,** like a
  gradient? It would give tier 0 back "no target".
- **OQ-53 — A renderer's capabilities:** groups, clips, image item.
- **OQ-54 — What an effect's owner may learn:** frame timing against
  kept targets; whether a fallback is reported.

## Questions for the owner

**Q1. How an output enters the z-order.** (a) A narrow image item
(pick): one render a frame; a SPEC addition; gives up what the
Summary lists. (b) A wide item, into which (a)
may grow later. (c) Cut the frame into
runs: a target a cut, and a list of shadowed cards cuts once a card.

**Q2. Opacity groups and nested shaped clips on a renderer without
them.** (a) Lowered to a target and an image, outside every limit
(pick): right pictures; full-size targets on a CPU renderer. (b)
Per-child opacity and one clip there, as Flatland: no targets; wrong
where children overlap; the cheaper first port. (c) Change Forma.

**Q3. `ShapeShadow`.** (a) Content, drawn whole (pick): tier 0 can
cause kept images and passes; it shows through a translucent caster.
(b) A node property at a fixed place: a second ordering rule.

**Q4. Projected shadows.** Neither is built here. (a) Sharp is what
OQ-10 starts from; 3c is tested as geometry (pick). (b) Soft from the
start: one closed-form pass for rounded-rect casters; adds the
product error between planes; no cheaper to keep.

**Q5. The limits.** Depth 4°; 16° effects, 4° backdrop regions, 6°
display areas a display, held by the root session. (a) A session's
own effects first; the rest split equally among its children that
have effects or `ShapeShadow`s, slack to the front-most; named shares override and,
with the embedder's use, never pass what it holds; backdrop regions
only by name (pick): one full-screen app in a shell has all the
shell does not use. (b) A fixed quarter° a child: a full-screen blur
at a small sigma in the only app always falls back.

**Q6. Reporting a fallback.** (a) Not reported; a debug-only query
(pick). (b) An event to the owner: a channel about load.

**Q7. The scale of level two.** (a) Left to e2 (pick). (b) (A) now:
m more passes a miss. (c) (B) now: unmeasured error and banding.

**Q8. An embedded session's backdrop.** (a) Stops at its own root
unless the embedder grants more on the viewport, and never more than
the embedder's own reach (pick): no pixels feed another session's
effect without the consent of whoever placed them. An embedded
session has no backdrop region by default either, so one viewport
setting can carry both. (b) Reads everything beneath on the gate
alone: the gate then vouches for every embedder. (c) Never past the
root.

## What approval covers

This design with its picks; sections 1, 4 and 5 as the contract;
probes e1 and e2, timed on Metal on one Apple GPU and reported as
that; the writing of e3's design. Steps e4 onward are approved in
order as each earlier one reports. No change to `SPEC.md`, a renderer
or the `Renderer` traits; no lighting; no projected shadow.

## Not known

- The time of any pass named here, on any GPU; the cost of a
  dependent pass on a tiler [F 7.2]; whether Spinext's image item can
  be byte-exact (OQ-51); whether Vello can serve as B.
- The error of the closed forms for a rounded rect; whether e1's
  kernel correction holds in two dimensions.
- The cost of rasterizing a projected outline every frame of a move;
  whether 3c's product error is visible; whether a blurred plane
  casts the shadow of its shape (assumed) or of its alpha [F 5.5].
