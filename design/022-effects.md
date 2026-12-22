# 022 — Effects on scene-graph nodes
Status: Draft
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
counted across sessions. A shadow of a known shape is not an effect but
a piece of content, `ShapeShadow`, which needs no pixels of any subtree.
The 2.5D plan's projected shadow is a third thing, a mask for one light
made of the casters' outlines, and is not a kind on a node at all.
Everything but opacity and clip is computed around the renderer, which
is asked for two generic things only: render a fragment of the scene
into a target, and draw an image as an item in z-order. An effect keeps
its input and its output separately, in its own grid, keyed on what
each reads, and is never drawn stale. Backdrop blur is specified, sits
behind a stronger gate with a count, and is built last.**

What a client sees: `opacity` and `clip` on any node; `ShapeShadow`
content (caster path, offset, sigma, colour); behind a gate,
`CreateEffect(kind)` and `SetNodeEffect`, with `Blur` the first kind;
behind a stronger gate, `BackdropBlur` on a clipped node. A client is
never told pixels and cannot read an effect's output.

What is built first: two probes that settle open costs (Steps e1, e2),
then the image item (its own design), then `ShapeShadow`, then `Blur`.

What it costs, as counted here [C]: a blur at rest, or under animated
opacity or a whole-pixel move, runs no pass. A miss runs 3 passes when
the input is rasterized at the blur's working scale, and m + 3 when it
is rendered at full size and halved m times (section 4). A full-screen
effect at 1080 × 2400 keeps 20.7 MB at sigma under 4 px and, with the
input at the working scale, 0.32 MB at sigma 20. No time is predicted:
none has been measured, on any GPU.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 How an effect's output enters the z-order | an image item in the renderer abstraction; a frame is never split for it | 2 |
| Q2 Group opacity on a renderer without groups (Forma) | lowered by the scene layer to the effect machinery, never a renderer change | 2 |
| Q3 The shape shadow's form on a node | content, not a property; drawn whole, order chosen by the client | 3a |
| Q4 Projected shadows: sharp or soft | sharp first; the soft form is specified and waits for OQ-10 | 3b, 3c |
| Q5 Depth, counts and bytes | depth 4°, 16° effects and 4° backdrop regions a display, 64 MB° of targets | 1, 4, 6 |
| Q6 Who learns of a fallback | nobody by default; a debug-only query for the owner session | 1 |
| Q7 Scale of an effect's kept input | decided by step e2, at the thresholds given there | 4, Steps |

## Terms

- **Fragment**: a subtree (a node and all beneath it, other sessions'
  content included) flattened for a render.
- **Effect space**: the grid an effect is computed in: the node's own
  axes, its origin moved to a whole device pixel, a unit of 2^m
  device pixels. **Working scale**: 2^-m, with m = max(0, ⌊log2(
  sigma_device / 2)⌋), so that sigma is 2 to 4 texels (Skia halves
  until sigma ≤ 4; findings 3.1).
- **Reach**: ⌈3 sigma⌉, where a Gaussian is cut (3 in Chrome, 3.25 in
  the Effects API; findings 2.2).
- **Level two**: an effect's kept input. **Level one**: its output.
- **Image item**: an image drawn at a place in z-order, as an instance
  is. **Coverage image**: a one-channel one, drawn with a colour.
- **Fallback**: drawing an effect's unmodified input (for a shadow,
  nothing). **Tiler**: a tile-based phone GPU.
- Marks: [F n] `research/effects-taxonomy-findings.md` by section; [R]
  read in the source named; [C] computed here; [I] inferred here; †
  as in the findings, not re-checked by a verification pass; **°** a
  threshold this design sets. SPEC is `spinext/SPEC.md`; BG is
  `plan/background.md`.

## Context

The study behind D-107 found that every compositor on a trust line
offers a closed set of effects or less [F 6], and that the common ones
(rounded clip, opacity, the shadow of a rounded rect) need no pixels
of a subtree [F 5.1]. Spinext has two of them exactly: a group's
opacity and clip, per pixel, with no intermediate image (SPEC R13,
R40, R48). The nearest precedent, the Fuchsia Effects API in review,
has one effect a transform, nesting to 8, a fallback and two levels
of retention in screen space [F 3.4, 4.2].

Three facts shape this design and are not in the findings:

1. **Spinext cannot draw an image.** An instance is a raster with one
   colour (SPEC R12), and a render writes the full-frame value of each
   damaged pixel from the background up (SPEC R44) [R]. It cannot draw
   over what a target already holds. So an effect's output can only
   reach the screen through a new kind of item, or by cutting the frame
   into runs that a later stage composites.
2. **Forma's published interface has no group.** It has ordered layers,
   each a fill with a blend mode or a clip; opacity exists only as a
   fill's alpha (section 2) [R].
3. **The projected shadow of BG is not a drop shadow** (D-107). Its
   geometry is worked through in section 3.

## Goals / Non-goals

Goals: the model on a node; where each kind is computed and what that
asks of the renderer abstraction; the three shadows kept apart;
retention that is never stale; damage; backdrop blur specified; tiers
for a Vector API; steps whose first two settle a cost.

Non-goals: the lighting model and how a shadow mask enters shading
(OQ-10, OQ-26); effects inside a picture [F 1]; blend modes, colour
matrix and masks as kinds (rare in shipped UIs [F 3.6]); inset
shadows; the image item's arithmetic in Spinext (OQ-51); any
measurement on a phone (none can be made here [F 7.2]).

## Design

### 1. The model on a node

**Conclusion: two properties, one optional effect, one fixed order.**

| On a node | Sort [F 1] | Always drawn | Gate |
|---|---|---|---|
| `opacity` (group) | local | yes | none |
| `clip` (a path, any shape) | local | yes | none |
| content `ShapeShadow` | shape known | no: may be left out | none |
| effect `Blur { sigma_x, sigma_y }` | neighbourhood | no: fallback | effects |
| effect `DropShadow` of the subtree; `ColourMatrix` | neighbourhood; local | no | effects; later |
| effect `BackdropBlur { sigma }` | backdrop-reading | no | backdrop |

- **Closed, one a node.** The kind is fixed when the effect is made;
  parameters are sticky and may be animated. A chain is nested nodes.
  A kind is added by a design, never by a client.
- **Order on one node, inside out:** children and content; the effect;
  the clip; the opacity; the transform. CSS's order (filter, clip,
  mask, opacity [F 2]) and the Effects API's [F 3.4]. The effect reads
  content past the clip's edge by the reach and its output is cut by
  the clip, so nothing an effect makes escapes its node's shape.
- **Sigma is in the node's own units**, an axis each; under the node's
  transform a blur may be an ellipse on screen. The first build
  honours effects under a translation and a uniform scale and falls
  back otherwise.
- **Depth:** at most 4° effect nodes on a path from the root, across
  sessions. Deeper ones fall back, innermost first: an embedder can
  cost a child its effect, never the reverse. The Effects API allows
  8 [F 3.4]; no usage evidence shows more than 2 [I, from F 3.6].
- **The fallback is the server's**, decided a frame and a node, for:
  depth; the byte budget (section 4); a count (16° effects, 4°
  backdrop regions a display, front-most kept, as Android keeps 10
  blur requests [F 5.4]); a transform not honoured; a capture that
  omits effects; a renderer with no image item. Opacity and clip
  never fall back. The owner is not told (Q6).
- **Bounds.** Blur: input, the subtree's bounds within the clip grown
  by the reach; output, the input's bounds grown by the reach, cut by
  the node's clip and its ancestors'. `ShapeShadow`: the caster's
  bounds moved by the offset, grown by the reach. `BackdropBlur`:
  output, the node's clip; input, that grown by the reach, cut at the
  display. Hit testing ignores all of them.
- **At a session boundary** an effect applies to every descendant,
  whoever owns it, as clip and opacity do. The child cannot tell;
  nothing is readable back; a capture may omit effects [F 5.4].

### 2. Where each kind is computed

**Conclusion: opacity and clip are scene structure and go to the
renderer where it has groups. Everything else is passes over images
outside it. The renderer abstraction needs two generic calls, neither
of which knows what an effect is.**

**A. Render a fragment into a target.** "Draw this list of items, at
this scale, into this target, writing exactly this damage." Spinext's
`Renderer::render(frame, tile, target)` is that call [R,
`spinext-core/src/renderer.rs`]; a working scale other than 1 means
the fragment's fills are rasterized at that scale, as a zoom does.
The M1 seam (`crates/render`, `Renderer::render(scene, target,
damage)`) has the same shape and no groups yet [R].

**B. Draw an image as an item.** An image (four channels,
premultiplied, or one channel with a colour) at a whole-pixel offset
and a scale of 2^m with linear filtering, with an opacity, inside
groups and clips like any instance. This is an image paint, which
every renderer in the study has [F 3.1]; it is not effect logic. It is
what lets a shadow sit under its caster and a blurred subtree sit
between its neighbours with the frame rendered once. Spinext lacks it
(Context, fact 1); adding it changes SPEC and is its own design
(OQ-51).

The other way to place an output, cutting the frame at each effect
into runs and compositing them in a later stage, makes every run
pixels and costs a target for each cut. A list of cards with shadows
would cut once a card. It is rejected (Q1).

| Kind | Inside the renderer | Around it |
|---|---|---|
| Group opacity, clip | the group (SPEC R13) | nothing; see Forma below |
| `ShapeShadow` | one coverage image, drawn (B) | the image is written by one small pass (3a) |
| `Blur`, `DropShadow` | the fragment (A); the output, drawn (B) | the blur passes |
| `BackdropBlur` | the frame beneath, over the region (A); the output (B) | the blur passes |
| Projected shadow | the mask's fills (A), one channel | lighting (OQ-10) |

**What Forma offers, as read.** From Forma's `src/lib.rs`,
`src/renderer/cpu.rs`, `src/renderer/gpu.rs`, `src/buffer.rs` and
`src/composition/`, and Carnelian's
`src/render/generic/forma/composition.rs` [R]. The painter crate
beneath Forma was not read.

| Need | Forma | Verdict |
|---|---|---|
| A, a target | `CpuRenderer::render(composition, buffer, channels, clear_color, crop)` into the caller's bytes; `GpuRenderer::render_to_texture` into a wgpu texture | yes |
| A, damage | CPU: `crop`, and a per-buffer `BufferLayerCache` that skips tiles that did not change. GPU: the signature has no region | CPU yes; GPU not as published |
| Path clip | `Func::Clip(usize)` on one layer, `Style::is_clipped` on the layers it clips; Carnelian puts a `Clip(1)` layer under each clipped layer | yes for one level; the count's meaning is undocumented in Forma's public API reference and nesting is not known |
| Group opacity | none: no group or isolation type is exported; opacity is a fill's alpha; 16 blend modes | **no** |
| B | `Fill::Texture` and `Image` are exported, and the GPU renderer keeps an atlas | plausible; filtering, alpha and one-channel use not known |

So "groups with opacity and clip cross the boundary" (D-107, pick 2)
holds for Spinext and not for Forma. The abstraction therefore lets a
renderer say whether it has groups. Where it does not, the scene layer
lowers a group whose opacity is below full and whose children may
overlap to A and B: the group is rendered into a target and drawn as
an image with that opacity. That is an effect with no kernel, on the
same retention and damage code, and Forma stays unmodified (Q2). A
port that wants only the core gets per-child opacity, as Flatland has.

**Crates.** A new pure-logic crate, `shapeland-effects` (kinds, order,
bounds, depth, keys, damage growth, fallback rules), with the passes
behind a trait it defines and implemented in a GPU crate of their
own. Both prototype-only. The core scene graph learns one neutral
thing: a node may be a *fragment boundary* with an outset.

### 3. Shadows

**Conclusion: three mechanisms that share one primitive, the blurred
coverage of a known outline.**

| | Needs | Edge | Lands | Is |
|---|---|---|---|---|
| a. `ShapeShadow` | caster path, offset, sigma, colour | soft | by the caster | content |
| b. Projected shadow | caster outlines, plane heights, a light | sharp | anywhere below, cut to each receiver | a mask for a light |
| c. The same, light with an area | as b, and the light's size | soft, width set by heights | as b | as b |
| d. Drop shadow of a subtree | the subtree's alpha | soft | by the subtree | an effect kind, later |

#### 3a. The soft shadow of a known shape

`ShapeShadow` draws colour × (the caster's coverage blurred by sigma),
moved by the offset. The client names the caster, as Core Animation's
shadow path does [F 3.5]; the server never derives it from content.
It is content (Q3): the client puts it on a node beneath the card, so
no ordering rule is needed, and a group opacity over both fades card
and shadow as one, which fading each cannot give [F 2.2]. It is drawn
whole, under the caster too.

Mechanism: one coverage image at the working scale, drawn by B.

- **Key:** the caster path's identity and revision, the 2 × 2 part of
  its transform, the fractional part of its position, sigma. **Not in
  the key, so free to animate:** the offset in whole pixels, colour,
  opacity, clips above.
- **Made by** one pass that evaluates the blurred coverage in closed
  form, for a rect or a rounded rect with equal corners (the forms
  Skia, Impeller and Vello evaluate [F 3.1]); otherwise by rasterizing
  the caster at the working scale (A) and two blur passes.
- **Size** [C]: a 400 × 300 caster at sigma 8 has m = 2 and an image
  of 112 × 87 texels, 9,744 bytes.
- Evaluating the closed form where the image is drawn, and keeping
  nothing, would put a shadow's formula inside the renderer. Step e1
  times what that rule gives up.

#### 3b. The projected shadow of the 2.5D plan

Not an effect and not a blur. Let the light be at height L above the
point ℓ of the ground plane, the caster's plane at height h_c, the
receiver's at h_r, with h_r < h_c < L. A point p of the caster's
outline lands on the receiver at

    q = s·p + (1 − s)·ℓ,    s = (L − h_r) / (L − h_c) > 1    [C]

so the shadow is the caster's outline scaled by s about the point
under the light. It is sharp, it can lie far from the caster, and it
is a different shape on each receiver height.

**What this design fixes.**

- **It is a shadow mask:** one channel, for one light and one receiver
  height, holding the coverage of the projected outlines of every
  caster above that height. It is made of fills, through A, never from
  the casters' pixels. Receivers at one height share it.
- **Cut to the receiver.** Each receiver uses the mask under its own
  background shape as a clip, which Spinext has for any path (SPEC
  R48). A shadow that crosses several receivers is one outline at
  several scales, one per height, each cut to its plane.
- **Several casters, one light.** Outlines on one plane are one fill:
  their union. Planes at different heights give masks at different
  scales, and the light a pixel keeps is the product of what each
  lets through. For a point light that is exact except at a pixel
  that two edges cross, where it is off by at most a quarter of the
  pixel, the same bound as a clip against content (SPEC R48, note).
- **Retention.** The key is the outline's revision, s, and the
  fractional part of the landing position. A raster is placed at whole
  pixels only (SPEC R11, R12), so:

| Change | Shadow | A kept raster |
|---|---|---|
| Light moves sideways by Δ | translates by (1 − s)·Δ, a different amount for each pair of heights | reused only when that is whole pixels |
| Caster moves sideways by Δ | translates by s·Δ | the same; a whole-pixel drag of the caster is not a whole-pixel move of its shadow |
| Light or caster changes height | changes scale | never reused |

  The pick is to rasterize the outline again on any such frame: one
  fill a caster plane, a receiver height and a light, with no content
  involved. Background shapes are simple outlines; the cost is not
  measured.
- **Damage:** the old landing and the new, each s·(caster bounds) +
  (1 − s)·ℓ, cut to each receiver's shape, for every receiver height
  below. Nothing near the caster is damaged unless the shadow is
  there. This is OQ-27's candidate (A) made concrete for shadows.

**What stays with OQ-10, OQ-26, OQ-27:** the lighting model; whether
masks are sampled around the renderer or inside the tile kernel;
skipping shading in shadowed tiles; and the damage of the *shading*
when a light moves, which changes every lit pixel [I].

#### 3c. A cheap way to better than sharp

**There is one, and for parallel planes it is exact, not a trick.**

Give the light a shape A in the plane z = L, uniformly bright. From a
receiver point q, the light point ℓ + a is hidden if the line between
them meets the caster's plane inside a caster. With H the sharp
shadow of 3b and

    k = (h_c − h_r) / (L − h_c)

that line meets the plane where H(q + k·a) says so [C]. Hence the
soft shadow is

    S(q) = (1/|A|) ∫_A H(q + k·a) da

the sharp shadow averaged over the light's shape scaled by k. For a
Gaussian light of width sigma_L it is a blur of sigma k·sigma_L. One
width serves a caster plane and a receiver height, and the penumbra's
width is the same along the whole edge, as geometry says it should be
between parallel planes.

| Case | Verdict |
|---|---|
| One caster plane, any number of casters on it, one receiver height | exact for the fraction of the light seen [C] |
| Casters on two planes above one receiver | the product of the two results is wrong where the two penumbrae overlap, by at most 1/4 of full light, and exact everywhere else [C] |
| A caster that also receives | not a failure: it only adds pairs. P planes need P(P − 1)/2 blurs a light |
| Brightness, not visibility | the light's falloff across its own area is ignored; small for a light small against its height [I] |
| A disc light blurred as a Gaussian of sigma R/2 | off by about 0.04 of full light at the worst of three points checked along an edge [C] |
| Planes not parallel, casters not flat | does not apply |

The same result is published (Soler and Sillion, "Fast Calculation of
Soft Shadow Textures Using Convolution", SIGGRAPH 1998), but only its
abstract was seen, in search summaries: the page hosting the paper
refuses automated readers. The geometry above stands on its own.

**What it shares with 3a:** everything but the transform. It is the
blurred coverage of a known outline: scaled by s, moved by (1 − s)·ℓ,
blurred by k·sigma_L. A rounded-rect background shape takes the same
closed form and needs no blur pass.

**What it costs:** one small one-channel image a pair of heights and a
light, at the working scale. **What it saves** [I]: a blurred image
may be moved by a fraction of a pixel and scaled a little by sampling
it, where a sharp raster must be made again, so under a moving light
the soft shadow may be the cheaper one to keep. Whether soft edges
are wanted in the 2.5D scene at all is OQ-10's (Q4).

**3d. The drop shadow of a subtree** is a later kind, `DropShadow`:
`Blur`'s machinery on the subtree's alpha, tinted and offset.

### 4. Retention

**Conclusion: two levels an effect, each keyed on exactly what it
reads, both in effect space. A kept image is used only when its key
matches; a mismatch recomputes in the same frame. Nothing is ever
shown late.**

| | Level two: the input | Level one: the output |
|---|---|---|
| Holds | the fragment as pixels in effect space | the effect's result, same grid |
| Key | effect node; the 2 × 2 part of its transform and the fractional part of its position; the scale it is kept at | level two's revision; kind and parameters |
| Redone when | content inside changes: only the damaged tiles are rendered again (SPEC R44) | level two changes, over that damage grown by the reach; or a parameter changes, whole |
| Not in the key | opacity, clip and whole-pixel position of the node and of everything above it | the same |

**What the scene graph knows that the Effects API's code does not**
[F 4.2, 4.4]. That code compares snapshots by pointer and keeps its
outputs in screen space, so a move of the effect, or a change by a
session that also owns content inside, redoes everything. Here:

| Change | Effects API † | This design |
|---|---|---|
| Opacity above the effect | nothing | nothing |
| Radius, by the session that owns the content | everything | level one only |
| Whole-pixel move of the effect | everything | nothing |
| One item inside changes | everything | the damaged tiles of level two; level one over the grown damage |
| Scale or rotation of the effect | everything | everything |

Keys are derived from what the pass reads, never from a hand-kept
list or a pointer, the fault that recurs in the exemplars [F 4.1].

**The scale of level two (Q7) is the one thing left to a step.**

| | (A) full size, then halved | (B) rasterized at the working scale |
|---|---|---|
| Passes on a miss | 1 + m + 2 | 1 + 2 |
| New rasters | none: the frame's own | every fill of the fragment, again at each new m |
| Bytes, full screen 1080 × 2400, both levels [C] | 10.4 MB + 10.4 MB / 4^m | 2 × 10.4 MB / 4^m: 5.2 MB at m = 1, 0.32 MB at m = 3 |
| Risk | the pass count on a tiler | thin strokes and small text at 1/8 scale [F 5.1] |

The keys, the order and the damage rules do not depend on the choice.
Under (B) a sigma that crosses a power of two re-renders level two.

**Bounds on memory.** All effect targets of a display share a budget
of 64 MB° (Q5). Level one goes first, least recently drawn first,
since it can be remade from level two; then level two. An effect that
cannot have its targets falls back. A node without an effect for one
frame releases both. Coverage images of shadows count in the same
budget and are dropped the same way.

**A channel, stated.** A hit is faster than a miss, so an owner who
can time frames learns that something beneath changed [F 5.4]. An
ancestor already places its child, so this adds little; for a
backdrop it is why the gate is stronger.

### 5. Damage

**Conclusion: an effect is the one place where a pixel depends on its
neighbours, so damage grows there and nowhere else; the growth is
done by the scene layer, in effect space, before the renderer sees a
rectangle.**

| Change | Recomputed | Damage on screen |
|---|---|---|
| Content inside a blur, damage d | level two over d; level one over d grown by the reach | d grown by the reach, rounded out to texels, cut by the clips |
| A blur's parameter | level one | the output's bounds, old and new |
| Opacity or clip on or above the node | nothing | the output's bounds |
| Whole-pixel move | nothing | the output's bounds, old and new |
| `ShapeShadow` offset, colour, opacity | nothing | its bounds, old and new |
| `ShapeShadow` sigma or caster | its coverage image | its bounds, old and new |
| Beneath a backdrop region, damage d | the backdrop target over d grown by the reach | (d grown by the reach) within the region |
| Projected shadow | 3b | 3b |

- Nested effects grow damage once a level, innermost first.
- Chrome widens damage for filters that move pixels and the Effects
  API redoes the whole effect [F 5.1]; growing by the reach is the
  exact rule for a kernel cut at the reach. Whether it is worth its
  bookkeeping against redoing the whole effect is measured in e2.
- **With the damage-tracked swapchain** (design/001): the rectangles
  above are ordinary damage and blit-forward is unchanged. Effect
  targets are not swapchain images: one copy each, no history, each
  written only over its own damage (SPEC R44, a target). Every render
  call still obeys "a pixel depends on the scene at that pixel only":
  the neighbourhood is read between calls, from images.

### 6. Backdrop blur

**Conclusion: specified now so nothing precludes it; built after
everything else, and only after step e8's measurement.**

- **Shape.** `BackdropBlur { sigma }` on a node with a clip, which is
  the region; without one the call is an error. It blurs what is
  drawn beneath the node and draws the node's subtree over that.
  Inside another effect or a lifted plane, "beneath" stops at that
  effect's or plane's own content, as CSS's backdrop root [F 5.4].
  Across planes it reads lit output and belongs to the lighting stage
  [F 5.5]; not built here.
- **Gate:** its own, stronger than the effects gate: it reads what
  parties who agreed to nothing drew [F 5.4]. **Count:** 4° regions a
  display, front-most kept. Fixed-cost kernels only. **Fallback:**
  the node's content over the sharp backdrop; a client must stay
  legible that way.
- **The split.** The items beneath are rendered a second time into a
  target covering the region grown by the reach (A, the item list cut
  at the node), blurred, and drawn at the node's place as an opaque
  image (B). The frame itself is rendered once, and may skip what the
  image hides (SPEC R41).
- **Retention.** Valid while nothing within the region grown by the
  reach is damaged; under scrolling content, never [F 5.2]. Stale
  reuse is not offered (D-107, pick 5).

### 7. Fit with a Vector API behind a gate

For OQ-50; the Effects API's planning notes are used only as the
findings give them [F 3.4, 6].

| Tier | Holds | A client in it can cause |
|---|---|---|
| 0, every vector session | pictures, group opacity, path clips, `ShapeShadow` | no full-size target and no pass a frame; small kept one-channel images, within the budget |
| 1, gated as the Effects API is | `Blur`; later `DropShadow`, `ColourMatrix` | targets and passes, bounded by depth, count and bytes; always droppable |
| 2, a stronger gate | `BackdropBlur` | a second render of what is beneath a region |
| None | projected shadows | they follow from heights and lights, which the scene's owner sets |

On a renderer without groups, tier 0's group opacity can cause a
target (section 2); the guarantee is then a property of the renderer
chosen, and is said so to whoever configures the tiers.

### 8. What is assumed of Metal or of Apple GPUs (D-103)

| Assumption | On Vulkan and tilers |
|---|---|
| A dependent pass is cheap enough that 3 on a miss is fine | not known: no source has the time of a second pass in a frame on a phone; a frame's fixed cost is about 50 µs on a Mali and 94 µs on a PowerVR, neither a bound [F 1.2 †]. The design keeps the count constant and at 0 on a hit for that reason |
| A compute dispatch may sit between render passes at no extra cost | not known [F 7.2, A3]. Spinext's composite is compute; blur passes may be either |
| Sampling an image with linear filtering inside the composite | available in Vulkan compute; cost not known |
| Targets are plain memory | bytes are counted the same; a tiler's stored pass is the cost, not the bytes |

Every time measured in the steps is of Metal on one Apple GPU and is
reported as that.

## Steps

Each is small and has a must-pass. e1 and e2 are probes in a research
directory, never merged into the renderers, and each settles a cost a
decision waits on. e3 onward wait for the step before.

| Step | What | Must pass | Decides, and the number that changes it |
|---|---|---|---|
| e1 | `ShapeShadow` three ways (findings M3): kept coverage image; closed form evaluated at every draw; nine-patch. Offset, colour and sigma animated | all three within 2/255° of a reference blur computed in f64 on the CPU | the form tier 0 ships. If making a path's image for a 400 × 300 caster costs over 0.5 ms°, an animated sigma or shape on a path caster is refused in tier 0. If evaluation at every draw is over 2×° faster than sampling the kept image, OQ-52 is put to the owner |
| e2 | Blur input two ways at sigma 5, 20, 80 (M1), and a one-glyph change beneath (M2), on text and thin strokes | both within 4/255° of a reference Gaussian of the full-size render, or the failing way is reported as failing | Q7: (B) for m ≥ 2 if at least 1.5×° faster on a miss and within the tolerance; else (A). Partial re-blur is kept if at least 2×° faster than whole on the one-glyph change |
| e3 | The image item: a design for the abstraction and for Spinext (OQ-51) | approved under D-1 | whether B is exact in SPEC's sense or held to a tolerance |
| e4 | `shapeland-effects`: kinds, order, bounds, depth, keys, damage growth, 3b's projection, as pure logic | property tests of P5 to P7; no graphics dependency | nothing; it is the contract in code |
| e5 | `ShapeShadow` in the Spinext demo, on e3 | P3; the differential test of "never stale" | |
| e6 | `Blur` with two levels in the demo | P1, P2, P4; the differential test | |
| e7 | Kept output under scripted animation (M6): fade, whole-pixel slide, fractional slide, radius change | hit counts as the tables of section 4 say | whether the fractional part of the position stays in the key, from visible shimmer |
| e8 | Backdrop: one frame as two renders against one (M4), then the kind | the measurement reported before any build | whether 4° is the right count |

Not chosen: M5 (group opacity depth) is about what is already built
and belongs to Spinext's own timing; M7's desk work is done above.
The projected shadow has no build step here; e4 carries its geometry
so that OQ-10's design starts from tested formulas.

## Predictions

| # | Prediction | False if |
|---|---|---|
| P1 | A blur miss runs 3 passes under (B) and m + 3 under (A); a change of sigma alone, within one m, runs 2 | a counter shows more |
| P2 | A blurred subtree at rest, under animated opacity above it, or moved by whole pixels, runs 0 effect passes and renders 0 fragment tiles a frame | any pass or tile is counted |
| P3 | A `ShapeShadow` runs 0 passes a frame under animated offset, colour or opacity, and its image for a 400 × 300 caster at sigma 8 is 9,744 bytes | a pass is counted, or the image is larger |
| P4 | With w × h an effect's input bounds and t = ⌈w / 2^m⌉·⌈h / 2^m⌉·4 bytes, no effect keeps more than 2·t under (B), or w·h·4 + t under (A) | a target is larger |
| P5 | The projected outline equals the caster's under q = s·p + (1 − s)·ℓ, and a sideways move Δ of the light moves it by exactly (1 − s)·Δ | a property test finds a counterexample beyond f64 rounding |
| P6 | For casters on one plane, the convolution of 3c differs from the average of 32 × 32 point lights over the same light shape by under 2/255° at every pixel | a pixel differs by more |
| P7 | For two caster planes, the product differs from that average by at most 64/255, and by under 2/255° wherever fewer than two penumbrae cover the pixel | either bound is passed |
| P8 | A frame drawn from kept targets is byte-equal to the same frame with every effect target dropped first, on one renderer and one GPU | any byte differs |

## Testing plan

- **Pure logic:** order, bounds, depth and counts by example; keys by
  a property test that changes one input and checks that exactly the
  levels of section 4's tables are invalidated; damage growth and P5
  to P7 against brute force.
- **Never stale** (P8): a differential test over random edits.
- **Pixels:** each kind against a CPU reference in f64, to a stated
  tolerance; the fallback byte-equal to the scene without the effect.
- **Counters** an effect: passes, fragment tiles, target bytes.
- New tooling: the CPU reference blur; a brute-force area-light
  sampler.

## Portability notes

- **Core-portable:** opacity and clip as node properties; the fragment
  boundary and damage growth by an outset. The core names no kind.
- **Prototype-only:** `shapeland-effects`, its passes, every kind,
  `ShapeShadow`, the shadow mask.
- **Forma unmodified.** A renderer is asked only for a render into a
  target and a textured fill, both in Forma's published interface; no
  shadow or lighting formula enters a renderer. Group opacity on Forma
  costs a target (section 2).
- **Android on Vulkan:** section 8.

## Alternatives considered

- **Fixed node properties only** (findings option A): no order by
  nesting, a new field a kind. Kept for opacity and clip.
- **A closed-library graph or client shaders on nodes** (C, D): pass
  counts set by the client, no trust story [F 6]. In pictures, later.
- **Cutting the frame into runs at each effect:** section 2.
- **A blurred-rounded-rect paint in the renderer**, as Vello has: a
  shadow formula inside the boundary; Forma has none (OQ-52).
- **Screen-space, display-sized targets** [F 5.3]: a move redoes
  everything; 10.4 MB an effect whatever its size.
- **Stale or late reuse of a backdrop blur:** against D-107 pick 5.
- **Projected shadows as blurred images of content:** they are
  outlines of opaque shapes (BG).
- **Snapping a sharp projected shadow to whole pixels:** half a pixel
  of error on a slow, sharp edge.

## Open questions introduced

- **OQ-51 — An image item in the renderer abstraction and in
  Spinext:** exact or to a tolerance, filtering at 2^m, one channel
  with a colour, its place in SPEC R12 and R40.
- **OQ-52 — May a closed-form coverage function be a paint,** like a
  gradient, or is "blurred rounded rect" shadow logic? Asked if e1
  shows it far cheaper than a kept image.
- **OQ-53 — A renderer's capabilities:** how a renderer says whether
  it has groups, nested clips, image items and damage.
- **OQ-54 — What an effect's owner may learn:** frame timing against
  kept targets; whether a fallback is reported.

## Questions for the owner

**Q1. How an output enters the z-order.** (a) An image item (pick):
one render a frame; Spinext needs a SPEC addition (OQ-51). (b) Cut the
frame into runs composited after: no renderer change; a target a cut;
a list of shadowed cards becomes all pixels.

**Q2. Group opacity on a renderer with no group.** (a) Lowered to a
target and an image item by the effect code (pick): tier 0 can cost a
target on Forma. (b) Per-child opacity only there, as Flatland:
overlapping children look wrong. (c) A group in Forma: against the
standing rule.

**Q3. `ShapeShadow`.** (a) Content, drawn whole, placed by the client
(pick). (b) A node property at a fixed place in the order: one call
fewer; a second ordering rule; nothing can go between shadow and
caster.

**Q4. Projected shadows.** (a) Sharp first; 3c tested as geometry and
built only if OQ-10 wants it (pick). (b) Soft from the start: free for
rounded-rect casters, and a kept soft image survives a moving light;
adds the product error between planes.

**Q5. The limits.** Depth 4°, 16° effects and 4° backdrop regions a
display, 64 MB° (pick). None is measured: half the Effects API's
depth, under Android's 10, six full-size targets at 1080 × 2400.

**Q6. Reporting a fallback.** (a) Not reported; a debug-only query
(pick). (b) An event to the owner: lets a client adapt; a channel
about load.

**Q7. The scale of level two.** (a) Left to e2 (pick). (b) (A) now:
no new rasters; m more passes. (c) (B) now: fewest passes and bytes;
unmeasured error on small text.

## What approval covers

This design with its picks; the model, order, bounds and keys of
sections 1, 4 and 5 as the contract; probes e1 and e2 in a research
directory, timed on Metal on one Apple GPU and reported as that; the
writing of e3's design. Steps e4 onward are approved in order as each
earlier one reports. It covers no change to `SPEC.md`, to a renderer
or to the `Renderer` traits, and no lighting work.

## Not known

- The time of any pass named here, on any GPU; the cost of a
  dependent pass on a tiler [F 7.2].
- What Forma's `Func::Clip(n)` counts, whether its clips nest, how a
  `Fill::Texture` is filtered, whether its GPU renderer can be
  confined to a region: the crate beneath its interface was not read.
- Whether Spinext's image item can be byte-exact (OQ-51).
- The cost of rasterizing a projected outline every frame of a move.
- The error of the exemplars' closed forms for a rounded rect.
- Whether 3c's product error is visible.
- Whether a blurred plane casts the shadow of its shape or of its
  blurred alpha [F 5.5]; its shape is assumed.
- How often real UIs would nest effects at all [F 7.3].
