# e3-d: draft design/024, an image item for the renderer abstraction and for Spinext (writer: Fable)

Write `design/024-image-item.md`, Status: Draft, with the `design-doc`
skill's template and its rule on revision coherence. Basis: D-111;
`design/022-effects.md` (Approved; frozen), section 2 above all, and
its OQ-51 and OQ-53; OQ-25 (Spinext has only a solid colour);
`spinext/SPEC.md`; the renderer abstraction (`crates/render`,
`spinext-core/src/renderer.rs`); the Metal crate's composite kernel and
its encoding; `spinext-cpu`, `spinext-simd`;
`spinext/reports/review-022.md` M4 and M5 (Forma);
`research/spinext-vulkan-feasibility-findings.md`;
`design/023-spinext-per-tile.md` (In review: the item must fit both
paths).

**The reader** (the owner) decides from this document alone: first
page with what changes, what it costs, the questions with a pick each.
Plain words, terms defined, at most about 500 lines.

Settle, or say why it cannot be settled yet:
1. **What the item is**, as the abstraction's text and as `SPEC.md`
   text would state it: geometry, image, offset, enlargement by 2^m,
   opacity, one channel with a colour, its place in z-order, groups
   and clips, damage, what an opaque image may hide.
2. **When an image must be finished**, and how a frame that makes
   images orders them before the composite, early chains (design/019)
   and two frames in flight included. Who owns an image, and when its
   memory may be reused.
3. **How `metal` finds and reads the images of a frame** (one atlas,
   an array, an argument buffer, plain buffers): compare on dispatch
   count, limits, format, filtering, and what each asks of Vulkan on
   the Pixel 9 and Pixel 11 classes of GPU (D-103).
4. **Exactness.** Whether `cpu`, `simd` and `metal` can agree byte for
   byte at a whole-pixel offset and at an enlargement by 2^m with
   linear filtering; if by integer arithmetic in the kernel, the
   formula and its proof or check; if not, the tolerance and what it
   does to the conformance checks. Colour space and premultiplication.
5. **The cost to frames with no image**: the composite kernel is the
   hottest loop. How a frame without images pays nothing, and the
   measurement that shows it.
6. **The way to the wide item** (any position, scale, rotation) that
   D-111 keeps open: what in the narrow item's form must not close it.
7. **Other users of the item**: photographs, colour emoji, a bitmap
   glyph cache (study B; thousands of small images a frame), video.
   Which of them this form serves, and which it does not.
8. **Forma and Vello behind the abstraction**, unmodified.
9. Steps, small, a must-pass each; predictions with a "false if";
   protected files each would need, by name.

Every number has a source; inference is marked. No code in the tree,
no GPU, no browser pane, no commit; write only the design. No Spinel
or sort source in a Fuchsia checkout, nothing under `private/` or
`spinext/spec-check/`. No local paths or personal names in it.

## Report

Under 400 words: the proposal in five lines; the questions with picks;
what is not settled; what surprised you.
