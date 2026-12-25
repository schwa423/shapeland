# Shapeland: Background & Vision

*Distilled from [initial-prompt.md](initial-prompt.md) (2026-08-16). That file is
preserved as the historical record; this file is the living restatement and wins
when they conflict. Decisions live in [decisions.md](decisions.md); unresolved
items live in [open-questions.md](open-questions.md); words are settled in
[glossary.md](glossary.md); sequencing lives in
[roadmap.md](roadmap.md); what each unmerged branch is for lives in
[branches.md](branches.md).*

## What this is

A prototype **vector scene graph** with the same general shape as Fuchsia's
[Flatland2 API](https://fuchsia-review.googlesource.com/c/fuchsia/+/1567748/35/sdk/fidl/fuchsia.ui.composition/flatland2.fidl)
(referred to here as `Flatland`). The central thesis to demonstrate:

> A multi-component UI can be composed and rendered such that **no pixel data
> exists except for the final rendering before display**, and this enables
> near-optimal damage-rect computation and incremental rendering.

It is a Rust/macOS application, not a Fuchsia system. Fuchsia's process
isolation and kernel primitives are replaced by in-process "toy" equivalents
that preserve the *shape* of the real thing, so the architecture clearly
illustrates — and could be ported to — the real multi-process design.

"Prototype" describes the toy platform layer, **not** the engineering standard.
Work proceeds methodically: designs are documented and approved before
implementation, and test tooling (pixel comparison, etc.) is a first-class
deliverable, not an afterthought.

## Toy platform

The prototype emulates the minimal slice of Fuchsia needed for the
architecture to be honest:

- **`Component`** — an instantiated object with its own thread,
  dependency-injected at startup with the capabilities it needs to fulfill its
  purpose. Analogous to a Fuchsia component in its own process.
- **`Kernel`** — a singleton injected into every `Component`, existing chiefly
  to mint *unforgeable* toy versions of Zircon kernel objects:
  - `Kernel::new_eventpair()` returns two peered objects usable to implement
    something like Scenic's
    [ObjectLinker](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/ui/scenic/lib/utils/object_linker.h).
    This is the mechanism by which mutually-untrusting components assemble
    themselves into a global scene graph — a key thing Shapeland demonstrates.
  - Channel-like communication: either a toy Zircon channel
    (SPSC async primitive) or, more likely, typed `Sender`/`Receiver` pairs
    transporting structs analogous to FIDL protocol messages (bidirectional
    protocols may need two such pairs). Exact design TBD
    ([OQ-1](open-questions.md)).
- **`Scenic`** — a toy implementation of Fuchsia's Scenic component. Other
  components talk to it via toy FIDL-like protocols, principally `Shapeland`.

## The Shapeland protocol

Each `Shapeland` session lets a client component manipulate a scene-graph
fragment which is stitched into the global scene graph via View/Viewport
connections, just as in Flatland.

### Nodes and transforms

Flatland's `Transform` is renamed **`Node`**. Nodes have a `transform`
*property*, which removes the terminological collision and permits a richer
transform model than Flatland's (which is limited to e.g. 90° rotations).

Following (loosely)
[`TrustedFlatlandFactory`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/sdk/fidl/fuchsia.ui.composition/trusted_flatland_factory.fidl),
components receive a **`ShapelandFactory`** that may gate access to API
capability tiers. For example, a client might request a transform mode of
`TRANSLATE_ONLY` or `ARBITRARY_3X3` (illustrative names; actual tiers TBD,
[OQ-2](open-questions.md)); the factory either establishes the session or
denies it. Restricting ordinary clients while granting more to privileged ones
may matter for the 2.5D lighting work below — constrained 2D content is likely
easier to "lift" into a 2.5D world.

#### Capability tiers as fast-path guarantees

Capability restriction serves *performance*, not just privilege. Analogous to
Flatland2: if all clients in a given frame modify only Layer and LayerStack
properties, the global transform graph computed last frame can be reused
bit-identically. Flatland2 cannot *prevent* a client from modifying the
transform graph; Shapeland can, by restricting API usage per session. A
capability profile allowing only `CreateTransform()` (exactly once),
`SetRootTransform()` (callable once), `SetTransformContent(LayerStack)`, and
layer-related methods makes it *statically impossible* for that client to fall
off the layer fast path — no per-frame checking required. Design threads in
[OQ-15](open-questions.md); this idea should also be fed back into Flatland2
itself ([upstream-flatland2.md](upstream-flatland2.md)).

More broadly, the API front-ends (picture-centric, node-centric,
factory/capability) should be co-evolved with an eye toward expressive
elegance, orthogonality, and performant implementation (e.g. caching
subcomputations whose inputs provably didn't change).

### API surface (sketch)

- Node/transform manipulation: create/release nodes, add children, set a
  node's content — the analogs of Flatland's `Transform`, `ReleaseTransform`,
  `AddTransformChild`, `SetTransformContent`.
- Content creation and manipulation. Initially two content types:
  - **`Viewport`** — created via `Shapeland.NewViewport(ViewportToken)`;
    Scenic links it to a corresponding View, analogous to
    `Flatland.CreateViewport(ViewportCreationToken)`.
  - **`LayerStack`** — behaves like the Flatland2 layer stack;
    `SetStackLayers` sets the back-to-front list of layers.

### The key difference from Flatland: vector layers

In Flatland, a layer describes how to composite *image/pixel* content with the
layers beneath. In Shapeland, a layer displays a **`Picture`**: a
representation of vector shapes, fill styles, etc. Because everything bottoms
out in vector paths, pictures can be flattened in the global scene graph
without intermediate rasterization.

The Picture-authoring API is TBD ([OQ-3](open-questions.md)); there may even be
multiple authoring APIs (e.g. a "kaleidoscope" API specifying reflection
symmetries) so long as they all lower to the same renderable representation.

"Path" is used in the standard vector-graphics sense: rects, circles,
piecewise linear/quadratic/cubic boundary segments, etc. The same path
representation serves both picture geometry and (later) the opaque background
shapes used for 2.5D shadow casting.

Whether `LayerStack` should exist at all is an open question
([OQ-4](open-questions.md)): a Picture is already a structured collection of
drawing instructions including transforms, but separately-composed pictures
let the renderer reuse previously computed global matrices when the transform
graph is unchanged — LayerStack exists to make that cheap.

**Which unit of text becomes a fill** (a learning from the Spinext
harness, [research/app-ui-framework-text.md](../research/app-ui-framework-text.md)
section 3): one fill per (glyph, size, subpixel phase), reused for
every occurrence, is the right default for UI text, because only
distinct glyphs are ever rasterized. One fill per line is the right
unit when positions leave the phase grid (rotated or skewed text,
fractional baselines), when glyphs overlap under opacity (separate
instances blend the overlap twice; one fill unions it), and for large
text whose glyphs do not repeat. For pan-only frames the two cost about
the same. Fewer subpixel phases are needed as text grows (the position
error is fixed in pixels), and none at the sizes where caches stop.

## Rendering strategy: near-optimal damage rects

This is the project's major efficiency goal. The renderer uses a
double-buffered scheme (triple if timing demands it — TBD). Two images `A` and
`B` alternate as the presented frame. When rendering frame *N* into image
`current` (which last held frame *N−2*'s pixels), either regenerate the whole
framebuffer, or:

1. **Blit** from `one_ago` (frame *N−1*'s image) into `current`, covering
   exactly the rects damaged when frame *N−1* was rendered. `current` is now
   pixel-identical to frame *N−1*.
   - This invariant is directly testable: `DCHECK(PixelsMatch(one_ago, current))`.
2. **Vector-render** only frame *N*'s damage rects into `current`, using an
   efficient vector renderer (initially Vello; see
   [D-2](decisions.md)).

Then repeat: frame *N+1* reuses frame *N−1*'s image, brought up to date by
blitting frame *N*'s damage, then vector-rendering frame *N+1*'s damage.

Known wrinkles, deliberately unsolved in the original sketch:

- **Full-render reset.** After a full-screen render of frame *N*, the *other*
  image is wholly stale, so frame *N+1* must effectively treat full-screen as
  its inherited damage. Naive bookkeeping (nulling out history) causes an
  endless loop of full-screen invalidations. Needs per-image validity/damage
  bookkeeping ([OQ-5](open-questions.md)).
- **Full-render threshold.** Beyond some damage coverage it is cheaper to
  regenerate the frame than to do fixup blits — especially when damage rects
  overlap heavily (we want to avoid repeatedly blitting the same pixels).
  Heuristic TBD ([OQ-6](open-questions.md)).

### Where damage rects come from

Damage computation is a *scene-graph-side* responsibility, not a renderer
feature. Open design threads:

- Structure the API so that seldom-changing properties, when unchanged in a
  frame, enable cheap conservative culling (in the spirit of game-engine
  LOD/culling). Example: if a picture is clipped to a bounding rect, and that
  transformed rect is itself fully clipped by an ancestor, the picture need
  not be drawn at all that frame — even if its contents changed.
- Should damage rects be explicit API, or derived — e.g. by caching bounds of
  specified paths? ([OQ-7](open-questions.md))

## Future directions

These are explorations to be designed for, not built first. The design should
stay modular (perhaps taking cues from ECS) so none of them tangle the core.

### 2.5D vector scenes with point lights and shadows

- The scene consists of vector images on parallel planes at different
  elevations (parallel-only is a simplifying start; could be relaxed later at
  engineering cost). Lights and camera sit above the highest plane.
- Shadows are perspective-projected from geometry on higher planes onto lower
  ones. Per light, diffuse/specular terms are computed for each fragment not
  masked by a higher plane's shadow. Planes draw front-to-back so occluded
  fragments are never shaded.
- Geometry is assumed **opaque** at first (avoids colored shadows; solid-color
  translucency would be easy, but translucent *gradient* shadow-casters are
  genuinely hard). Opaque casters also enable optimizations: the naive
  implementation shades every unoccluded fragment per light (shadow just
  multiplies the contribution toward zero at boundaries); an advanced one
  skips lighting for fully shadowed pixels/tiles entirely.
- **Smooth 2D ↔ 2.5D transitions**: the lighting model (TBD) includes an
  ambient term. When animating a 2.5D-embedded app UI up to full-screen 2D,
  ambient animates to 1.0 while each light's intensity animates to 0.0; once
  full-screen, switch to cheaper unlit shaders where ambient is implicitly 1.
- **Liftable 2D content**: to make 2D content easy to lift into 2.5D, require
  an opaque *background shape* per client. The client draws freely on top of
  it (appearing "painted" onto that plane); the background shape is both the
  shadow caster and the clip boundary, so nothing escapes it that would break
  scene lighting. The background shape uses the same path representation as
  picture geometry.

### Effects attached to scene-graph nodes

Renderers like Vello are moving toward effects (e.g. blur) applied to some
content and composited with unaffected content (current status/timeline needs
research — [OQ-8](open-questions.md)). Exposing effects *within* a picture is
straightforward; the ambitious idea is attaching **Effects to nodes**, applying
to the entire subtree beneath — letting e.g. a window-manager client blur
content contributed by child components.

The efficiency tension: applying standard blur requires materializing a
subtree as pixels, which cuts against the optimal-blit/damage-rect vision.
But knowing the path geometry (unlike a purely image-based compositor) may
allow optimizations such as:

- not materializing regions that are fully opaque/unaffected;
- materializing only the tiles a blurred tile needs, staying within GPU cache
  and reusing tile memory, rather than flushing whole intermediate images.

There is a taxonomy of effects with different trade-offs. **Group opacity** is
an instructive simpler case: applying opacity per-layer differs visually from
compositing the group then applying opacity once; like blur it needs
sub-composition, but unlike blur it is purely local (each output pixel depends
only on the pixels directly beneath it). None of this is built early; the goal
now is to flesh out the sketch and keep the design from precluding it.

### Integration with an image-based (Flatland-like) model

A scene graph may resolve to a mixed list of image-based and picture-based
layers. An unbroken run of picture layers can always be flattened into a
single image, which then composites trivially with image layers in the usual
way. More sophisticated flattening is possible — e.g. two picture-layer runs
separated by an image layer whose bounds overlap neither can still share one
image. Whether that pays off depends on workloads; it won't be built early
(visual impressiveness comes first) but the design must not preclude it.

## Portability to Fuchsia

The prototype must have the right *shape* to be ported into native Fuchsia
components, in a minimal amount of code, likely by someone wanting only a
subset of the functionality. Constraints this imposes:

- The Fuchsia port would likely use **Forma** as its renderer. Forma's
  standalone GitHub repo is archived, but Forma is live and maintained in the
  Fuchsia tree as the renderer for Carnelian (which remains load-bearing) —
  so it is a real target, not a legacy one. Vendoring new third-party crates
  just for an example is undesirable there.
- **Forma must not require modification** (e.g. for shadowing/lighting).
  Lighting/shadow work must therefore compose *around* the renderer — as
  separate passes over rendered output — not inside it.
- The design should draw an explicit line between the **core-portable**
  subset (scene graph, sessions, linking, damage rects) and **prototype-only
  extensions** (2.5D lighting, fancy effects), and keep them modular.
- Sub-crates should be written in a testable, orthogonal way such that a port
  *could* use them as-is, even if it chooses not to.

## Engineering approach

- Rust; macOS as the host platform (windowing/presentation stack detailed in
  the M1 design doc — expected: winit + wgpu + Vello).
- Renderer accessed through a narrow abstraction so Forma could sit behind it
  unmodified ([D-2](decisions.md)).
- Design docs before implementation, approved explicitly by the user
  ([D-1](decisions.md)); process encoded in `.claude/skills/design-doc/`.
- Test tooling built deliberately: pixel-comparison (`PixelsMatch`),
  offscreen render harnesses, golden images as appropriate.

### Where input is checked

Input is checked where it enters. The layer that talks to clients (sessions, and the
checks of a scene before it is drawn) refuses what is illegal, with a reason, before it is
queued. Layers below are strict and need not be forgiving: Spinext returns an error and
never repairs its input, and Shapeland treats that error as our own bug. It is an error and
not an assertion, since other programs may use Spinext without that layer. A lower layer
reports only what could not be checked earlier, such as running out of memory or losing the
GPU. A client is told of a refusal and why (D-185); what an application should do with it
is OQ-116.
