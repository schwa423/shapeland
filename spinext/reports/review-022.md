# Review of design/022 (effects on scene-graph nodes)

Reviewed: `design/022-effects.md` at `49cb076` (Status: Draft, 655 lines), against
D-107, D-84, D-103, `spinext/steps/d022.md`, the findings and their notes,
`plan/background.md` (BG), OQ-10, OQ-26, OQ-27, OQ-50, `spinext/SPEC.md`, both
`Renderer` traits, and Forma's own source with its painter crate (Fuchsia,
`src/graphics/lib/compute/forma` and `.../surpass`) and Carnelian's Forma backend.
Read only: nothing built, no GPU. Small calculations were run in throwaway scripts.
Marks: [R] read at the place cited; [C] computed here; [I] inferred here. "L" is a line
of the design.

## (a) Verdict

**Ready after listed fixes: 9 must-fix, 15 should-fix.** The structure holds: opacity and
clip as properties, a closed set of effects, the three shadows kept apart, passes around the renderer.
The geometry of 3b and 3c is right, and the owner's correction on shadows is carried out
faithfully. The faults are in the parts the approval would make a contract (sections 1, 4
and 5): the "not in the key" list and the damage rule are wrong as written, so frames
would be stale; the image item is too narrow for uses the design gives it; and what is
said of Forma does not survive reading its painter. No pick is overturned. Q1, Q2, Q4, Q5
and Q7 need their text or terms changed (section (e)).

## (b) Must fix

### M1. Clip, whole-pixel position and sigma are read by a kept image, but are left out of its key

Evidence. Section 4's table (L382) leaves "opacity, clip and whole-pixel position of the
node and of everything above it" out of both keys, and section 5 (L435-436) recomputes
"nothing" for a clip change or a whole-pixel move. But by section 1 (L151-153) the input
covers only "the subtree's bounds within the clip grown by the reach", and the output is
cut by the clip and the ancestors' clips. So the clip decides which pixels exist:
- A blur in a scroller moves by whole pixels under a fixed ancestor clip. The strip that
  scrolls in was never rendered. The same goes for a node's own clip that grows (a card
  expanding).
- Sigma grows on a clipped node: the reach grows, so the input needs pixels it lacks.
  "Radius: level one only" (L392) and "a change of sigma alone runs 2" (P1) are then false.
- Without any clip the input is the whole subtree, however large: only `BackdropBlur` is
  cut at the display. Adding a cut at the display, as the Effects API does [F 3.4],
  creates the first problem for every effect partly off screen.

Opacity is the only one of the three that is free without a condition.

Fix. Each level carries a **valid region** in effect space. The region needed is (visible
output, cut by the clips and the display) grown by the reach. A hit needs the key to
match and the needed region to lie inside the valid one; otherwise the difference is
rendered as damage. Correct both tables, "Bounds", P1, P2 and the first page ("a
whole-pixel move runs no pass" holds only when nothing new comes into view).

### M2. The keys do not hold the content, nor what a nested effect did

Evidence. L373-374: "A kept image is used only when its key matches". Level two's key (L380)
is the node, a transform and a scale. The content is not in it; correctness rests on
applying each frame's damage. Two ways to go stale:
- **An effect that is not drawn for some frames** (scrolled off, opacity 0, occluded,
  fallen back) keeps its targets: eviction is by "least recently drawn". Damage inside it
  during those frames is a per-frame thing and is lost. This is the per-image bookkeeping
  problem of OQ-5, and L449 says effect targets have "no history".
- **A nested effect falls back, or stops falling back** (budget, count, depth), with no
  scene change. The outer input then holds the other version. The Effects API compares
  "nested effects' output revisions" [F 4.2]; nothing here does. The same holds for a
  capture that omits effects and for a second display: the key has no display, although
  counts and budgets are per display.

Fix. Every kept image has the scene revision up to which damage has been applied; damage
accumulates for it while it is not drawn (or it is dropped). A change in a nested effect's
drawn form is damage to its parent. Add display or capture to the key. Name all of these
in P8's random edits: hide and show, budget pressure, clip changes, capture. As written,
"random edits" need not include any.

### M3. The damage rule for a blur is too small at a working scale

Evidence. L433 and L443-446: damage is "d grown by the reach, rounded out to texels", "the
exact rule for a kernel cut at the reach". At working scale 2^-m three more things spread a
change: d touches whole texels *before* the blur; the kernel's radius is
⌈reach / 2^m⌉ texels; and linear filtering at the draw carries a changed texel half a texel
beyond its cell. Example, sigma 20, m = 3, d = [0, 1): the rule gives [−60, 61), rounded
out [−64, 64). Texel 0 changes, so blurred texels −8 to 8 do, and pixels in [−68, 76) can.
In a one-dimensional model with 8-bit stores [C], 169 of 2,000 random one-pixel changes and
240 of 2,000 eight-pixel changes altered a pixel outside the stated damage. The size is one
level, but P8 is byte equality, and blit-forward would keep the wrong byte.

Fix. State the rule in texels: T(d) = the texels d touches at level two (under (A), after
the halvings); blurred texels = T(d) grown by ⌈reach / 2^m⌉; screen damage = those texels'
pixels grown by half a texel, rounded out to pixels. The same margin applies to an
output's bounds. Test it by brute force in e4 at m = 0 to 5.

### M4. The image item (B) is narrower than what the design asks of it

Evidence. B is "at a whole-pixel offset and a scale of 2^m" (L176-178). But:
- 3c's saving (L361-364) is that a soft shadow "may be moved by a fraction of a pixel and
  scaled a little by sampling it", and Q4(b) tells the owner "a kept soft image survives a
  moving light". B allows neither. A shadow moves by (1 − s)·Δ, almost never whole pixels.
- e7 decides whether the fraction "stays in the key"; under B nothing else is possible.
- **Nesting.** Under Q7 (B) a fragment is drawn at the outer effect's scale. A
  `ShapeShadow` (m = 0) or inner blur inside a sigma-20 blur must be drawn at 1/8:
  a scale below 1, where linear filtering skips texels, and an offset that is no whole
  texel. Neither the item nor `ShapeShadow`'s key (L252-255, no target scale) covers it.
  The first ordinary use, a blurred panel with shadowed cards, hits this.
- **One channel.** `ShapeShadow` for a path and the shadow mask go "through A, one
  channel". Spinext's target is four bytes a pixel (SPEC R6, R44) and Forma writes four
  channels [R]. A one-channel render is a third request, or an extra pass and four times
  the bytes. "Two generic things only" (L21) is not yet true.

Fix. Either B takes any translation and a uniform scale, with a stated rule below 1, or
3c, Q4(b) and e7 lose their claims. Say which, before e3 inherits it. Say how a nested
image is drawn at an outer working scale (simplest: its key gains the scale it is drawn at
and it is made again). Say what A writes for a mask.

### M5. Forma: the painter settles the "not known" rows, mostly against the design

Read in Forma's painter crate, `src/painter/mod.rs`, `src/painter/style.rs` and the clip
pass; the design left it unread (L202, L646).

| Need | What the source says [R] |
|---|---|
| Filtering | `Texture::color_at` converts coordinates to integers and reads one texel: **nearest only**, clamped at the edge. An output at 1/8 scale is drawn as 8 × 8 blocks |
| Opacity, tint, one channel | None. `Fill::Texture` is a transform and an image; `Style` adds only `is_clipped` and a blend mode. Each opacity or colour is a new image |
| Alpha | An image's alpha is straight and its colours are decoded to linear; the renderer's output is premultiplied in linear light, then encoded. Output cannot be fed back without a conversion |
| Changing an image | `Image` owns an immutable half-float copy (8 bytes a pixel) with a new id at every construction. There is no partial update and no way to pass a GPU texture |
| `Func::Clip(n)` | Clips layers from its order to order + n that have `is_clipped`. The painter has **one** clip slot; a second clip within range replaces the first's mask, it does not intersect. **Clips do not nest** |
| `crop` | One rectangle, rounded out to 16 × 16 tiles |
| GPU renderer | Behind a feature that needs a `renderer` crate absent from the Fuchsia tree; the in-tree build does not list `gpu.rs`. **In Fuchsia, Forma is a CPU renderer** |

Carnelian's own `Fill` has no texture at all [R], so a port through Carnelian lacks B.

So L562-563 ("a render into a target and a textured fill, both in Forma's published
interface") is wrong in effect: outputs must be enlarged to full size and given their
opacity outside Forma, and "animated opacity runs no pass" fails there. And D-107 pick 2
fails for **clips** too, not only opacity: a rounded card inside a rounded panel needs a
target. Finally, section 1 says opacity and clip "never fall back" (L150), while Q2 lowers
them onto targets with a budget, a count and an item the renderer may lack.

Fix. Replace the table's rows with the above. Drop "GPU renderer" from the Forma case.
Split B into what any renderer gives (one texel a pixel, whole-pixel offset, opacity baked
in) and what a capable one adds, with the scene layer supplying the rest. Extend Q2 to
nested clips that are not rectangles. Say that lowered groups are outside the effect count,
depth and budget, or that they can fail.

### M6. P1, P3 and P4 are false by the design's own rules

- **P1**: "a change of sigma alone, within one m, runs 2". Under (A) only the full-size
  input and the output are kept (L406, P4), so the m halvings run again: m + 2 passes. It
  is 2 only at m = 0 or if the halved image is kept, which costs bytes the table omits.
  M1's reach case also applies under (B).
- **P3**: 0 passes "under animated offset". The key holds the fractional part of the
  position (L253) and only "the offset in whole pixels" is free (L254). An eased slide
  lands on a new fraction nearly every frame. The same slip is in section 5's table (L437).
  A fraction also makes the 112 × 87 image up to a texel larger each way.
- **P4**: "2·t" with t from the *input's* bounds, but the output's bounds are the input's
  grown by the reach (L152). At 400 × 300, sigma 8, no clip, (B): 30,000 + 38,976 = 68,976
  bytes against a bound of 60,000 [C].

Fix the predictions, and state scratch: the halvings and the first blur direction need
targets that neither P4 nor the 64 MB° mentions.

### M7. Backdrop blur: session boundary, groups, and the generic tables

Evidence.
- Section 6 stops "beneath" at an enclosing effect or plane (L462). The findings' own rule
  is that "an embedded party's backdrop stops at its own root" [F 5.4]; the design neither
  adopts nor rejects it. As written, an embedded session with the gate reads its embedder's
  pixels. That is the case the gate exists for, and the owner is not told it is open.
- "As CSS's backdrop root" is not accurate: opacity below 1 and clip-path also form one
  (notes, `fuchsia-ca-css.md` 3.2), while Android's groups do not (`android.md` 1). "The
  item list cut at the node" (L472) inside a half-opaque group has no defined result.
- The exemption of whole-pixel position (L382, L436) covers every kind, but a backdrop that
  moves reads different pixels: it must be redone.
- "Valid while nothing within the region is damaged" (L476) counts the panel's own content,
  so a blinking cursor in the panel redoes the blur. It should say "nothing *beneath*".
- Counts are "front-most kept" over all sessions: a child with 16 blurs in front takes them
  all from its embedder and siblings. That contradicts the depth rule's principle, "never
  the reverse" (L143). Android's count has this flaw (`followup-6-compositors.md`).

Fix. Rule on the session root (suggested: stop there unless the embedder grants more) and
on groups; except `BackdropBlur` from the two tables; give counts and bytes a share a session.

### M8. Several steps cannot fail, or fail for the wrong reason

| Step | Problem | Change |
|---|---|---|
| e1 | "All three within 2/255". A rasterized caster at sigma 8 (m = 2, 2 texels; the design's own example), sampled linearly, misses by 2.8 levels at a straight edge; 2.5 at sigma 4 [C, 1-D model]. Narrowing the kernel by the texel box and the filter (1/4 texel²) gives 1.8 and 1.2. The closed forms' error is in "Not known" | State the compensation; let a way fail and be reported, as e2 does; add sigma 4 and 8 |
| e2 | "Or the failing way is reported as failing": always passes. No sigma has m = 2, where the rule "(B) for m ≥ 2" starts | If neither way passes, stop for the owner. Add sigma 10 |
| e2 | A maximum error of 4/255 cannot see banding. The Effects API limits the last enlargement to 4× for that reason (`followup-7-effects-api.md` 3a); here it is 8× at sigma 20 and 32× at sigma 80, from 8 bits | Measure steps on a smooth ramp; decide a cap on the enlargement |
| e7 | "From visible shimmer": no figure | Give one, such as the largest change of a pixel between frames beyond the reference's |
| e8 | "Measurement reported"; 4° has no number that changes it | Give the cost a region above which the count falls |
| P6, P7 | The reference, 32 × 32 point lights, has its own error: over 2/255 once the penumbra passes about 64 px (3.4 levels for a square light and 4.3 for a disc at 256 px) [C]. P6 would fail with the geometry correct | Bound the penumbra (≤ 32 px gives under 1 level), or scale the samples with it |
| P5 | Tests the formula against itself | Test against a ray from the light through p |

Also, e1's 0.5 ms° and e2's 1.5×° are Metal figures on one Apple GPU that would fix tier 0's
contract and the kept scale everywhere, which D-103 and section 8 warn against. Call both
outcomes provisional for other platforms.

### M9. Deciding from the first page alone

A reader would conclude, wrongly:
1. **That the projected shadow gets built.** Q4's pick is "sharp first" and the summary
   calls it "a third thing". Only L527 says it has no build step here. This is the shadow
   the owner's correction was about; "What is built first" must say it.
2. **That tier 0 is free of targets and passes.** L487: "no full-size target and no pass a
   frame". A `ShapeShadow` is a kept offscreen image; an animated sigma, shape, scale or
   fractional move runs one to three passes a shadow a frame; at sigma under 4 px a
   full-screen caster's image is full size (2.6 MB). The findings' promise of "no offscreen
   target, by construction" [F 6] is lost by this mechanism, and must be said to be.
   Shadows have no count, and 100 cards under a zoom are 100 passes: the spirit of D-84
   asks for one pass that writes many images, from an atlas.
3. **That blur works on any renderer behind the seam** (M5).
4. **That "at rest" costs hold in a scroller** (M1).

## (c) Should fix

- **S1. More than two planes.** The quarter is right for two. For n planes with aligned
  edges the product can be off by 0.38 (three), 0.47 (four) [C]. 3b and the table in 3c
  speak of planes in general; give the bound for n, and add it to Q4(b).
- **S2. Direction of that error.** It is a covariance: where both casters hide the same part
  of the light, the product is too dark. Say so; it tells OQ-10 what would be seen.
- **S3. The camera.** 3b's q is a point on the receiver's plane. It is a screen position
  only if planes are drawn without perspective. BG has a camera above the planes. State the
  assumption, or map each plane to the screen before "damage".
- **S4. Union.** "Outlines on one plane are one fill" fails under NonZero when two
  overlapping casters wind opposite ways: +1 − 1 = 0, a lit hole. Orient them, or use one
  fill each with maximum. A caster cut by an ancestor's clip needs a rule too.
- **S5. 3b's key** omits the plane's own 2 × 2 transform, which `ShapeShadow`'s key has. Its
  change table omits the *receiver's* height, which changes s.
- **S6. 3b's damage.** "Nothing near the caster is damaged unless the shadow is there" is
  true when the light moves; when the caster moves, its own old and new bounds are damaged.
- **S7. s has no limit** as h_c nears L. SPEC R7 rejects a fill beyond 32,768 px, so a
  1,000 px caster fails at s of about 33. Cut the outline to the receiver first.
- **S8. The budget** is sized for a phone, and the prototype runs on a Mac. At 3456 × 2234
  one full-screen effect at sigma under 4 px is 61.8 MB; at 5120 × 2880 it is 118 MB and
  always falls back [C]. State the budget in display areas (about six).
- **S9. Sigma 0.** A blur animated to 0 still runs 3 passes, and falling back is not
  byte-equal to drawing the children directly. Give a threshold (the Effects API uses 0.3
  px) and say the picture may change by a level there.
- **S10. "Sigma is 2 to 4 texels"** (L61) holds only from sigma 2 px up.
- **S11. (B)'s cost is understated.** Whole-pixel clip rectangles and offsets (SPEC R12) are
  not whole at 1/2^m, so clips become path clips and repeated glyphs need new phases.
- **S12. "Nothing an effect makes escapes its node's shape"** (L136) needs a clip on the
  node. Say whether a child session's blur is cut at its viewport.
- **S13. Penumbra "the same along the whole edge"** is true for a round light; for others it
  varies with the edge's direction. The convolution is with the light's shape mirrored
  (S = average of H(q + k·a)); the design's formula is right, the findings' sentence is loose.
- **S14. Translucent casters.** The shadow is "drawn whole, under the caster too", so it
  shows through a translucent card; CSS cuts it out. Put this in Q3.
- **S15. A backdrop image is not always "opaque"** (L473): inside an effect its backdrop may
  be transparent, and the clip's edge pixels are partial, so SPEC R41's skip needs a condition.

## (d) Checked and found right

- **Projection.** q = s·p + (1 − s)·ℓ, s = (L − h_r)/(L − h_c), and the moves (1 − s)·Δ and
  s·Δ: derived independently from the ray, and agreeing on 100,000 random cases to 1e-13.
- **Convolution.** k = s − 1; the line from q to ℓ + a meets the caster's plane where
  H(q + k·a) says: same check. "Exact for one caster plane, any number of casters" holds,
  because the map from the light's plane to the caster's is affine for a fixed q.
- **The quarter for two planes.** The error is the covariance of two 0-or-1 variables, so at
  most 1/4, and 0 where either is constant. Reached; 0.240 in 3,000 random disc cases.
- **The disc as a Gaussian of R/2.** The largest error along an edge is 0.0405, at 0.39 R.
- **P(P − 1)/2 pairs**; 112 × 87 = 9,744 bytes for whole-pixel placement; 10.4, 20.7, 5.2
  and 0.32 MB; six targets in 64 MB; 3 and m + 3 passes on a miss.
- **The owner's correction.** Sharp; scaled and shifted by the heights; damage at the old and
  new landing, not around the caster; cut to each receiver; several receivers at several
  scales. The lighting model is left to OQ-10. The shape shadow's blur and bounds are not used for it.
- **SPEC citations** R6, R11 to R15, R40, R41, R44, R48. Spinext has no image paint, and its
  render writes from the background up: Context fact 1 is right, and so is the case for B
  against cutting the frame.
- **Forma facts already in the text:** no group; 16 blend modes; opacity as a fill's alpha;
  the CPU signature; the buffer cache; Carnelian's `Clip(1)`.
- **The Effects API rows** match F 4.2; order (effect, clip, opacity) matches both sources.
- **Core and prototype** are kept apart, and no lighting or shadow formula enters a renderer.
  Decoration against meaning is the right line for the fallback.
- The published soft-shadow paper is said to be unseen, and the derivation does not lean on it.

## (e) The seven picks

| Q | Pick stands? | What the owner should be told |
|---|---|---|
| Q1 | Yes | B must be defined more widely, or features dropped (M4). On Forma it gives nearest sampling with no opacity (M5) |
| Q2 | Yes, extended | It must cover nested clips as well as opacity, with full-size targets on a CPU renderer. Option (b) is more attractive for a first port than the text suggests |
| Q3 | Yes | It gives up "tier 0 causes no target" (M9), and shows through translucent cards (S14) |
| Q4 | Yes | Option (b)'s main argument, a kept image under a moving light, is not possible with B as specified (M4). Neither form is built here |
| Q5 | Counts yes; bytes no | 64 MB° fails on the project's own displays (S8); the limits need a share a session (M7) |
| Q6 | Yes | |
| Q7 | Yes, leave to e2 | Add an m = 2 case, a banding check and a cap on enlargement (M8). (A) reruns the halvings on every sigma change (M6) |

One question is missing: **does an embedded session's backdrop blur read its embedder's
pixels?** (M7)

## (f) Not verified

- Every time and threshold marked °: none has a measurement behind it, as the design says.
- The error figures in M3 and M8 are from one-dimensional models with a sampled Gaussian cut
  at ⌈3 sigma⌉ texels; a build may choose another kernel. They show the bounds are not
  safe, not what a build would give.
- Whether Vello behind the M1 seam can serve as B; it was not read for this review.
