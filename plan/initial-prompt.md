# Background / Goal

The goal is to implement a *prototype* vector scene graph with the same general shape as the [Flatland2 API](https://fuchsia-review.googlesource.com/c/fuchsia/+/1567748/35/sdk/fidl/fuchsia.ui.composition/flatland2.fidl), henceforth referred to as `Flatland`.  This is a bit of a brain dump, which will need to be structured and prioritized in order to plan and implement.

Differences:
- This will not run on Fuchsia, nor will it orchestrate a scene graph across multiple isolated processes (although it will clearly illustrate how this would be done).  Instead it will be a Rust/MacOS application which uses "toy" versions of various Fuchsia system capabilities.
    - `Component` is an instantiated object with its own thread, and which is dependency-injected at startup with access to capabilities which it can use to fulfill its purpose.
    - `Kernel` is a singleton object which is injected into each instantiated `Component`.  It mostly exists to create unforgeable toy versions of Zircon kernel objects.  For example:
        - `Kernel.NewEventpair()` returns two peered objects which can be used to implement something like Scenic's [ObjectLinker](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/ui/scenic/lib/utils/object_linker.h), which plays a crucial role in allowing components to assemble themselves into a global scene graph; this is a key part of what the `shapeland` project aims to demonstrate
        - `Kernel.NewChannel ()` may or may not exist; if it does it would emulate Zircon channels as a SPSC async communication primitive.  However, this might be too low-level; instead we might instead mint Sender/Receiver pairs that transport structs analogous to FIDL protocols (these might need to come as two pairs, Sender/Receiver and Receiver/Sender, to model bidirectional communication.  Or maybe there's a better approach? TBD).
    - `Scenic` is a toy implementation of Fuchsia's Scenic component, which components can interact with via toy FIDL-like protocols, including `Shapeland` which is described below.
- Transform model should be less constrained than Flatland.  For example, definitely want something more flexible than 90 degree rotations.
    - Maybe let's rename Flatland's `Transform` to `Node`.  Then nodes can have a `transform` property, and we don't run into terminological confusion
    - Following (loosely) [`TrustedFlatlandFactory`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/sdk/fidl/fuchsia.ui.composition/trusted_flatland_factory.fidl), components are instantiated with a `ShapelandFactory` which may not allow them access to full API features.  For example, they could request a transform mode of TRANSLATE_ONLY, ARBITRARY3x3 or whatever (these are just examples, actual choices TBD), and depending on factory configuration the Shapeland session would either be established, or denied if the client isn't allowed all of those capabilities
        - restricting some clients, while allowing more capabilites to privileged clients, might be important for the 2.5D shadowed/lit vector worlds sketched out later.  Restricting clients *might* (or might not) make it easier to take content designed for 2D, and "lift" it into a 2.5D world.

The main idea is to demonstrate the feasibility of a *vector* scene graph where no pixel data exists except for the final rendering before display.  To this end, the `Shapeland` protocol is quite similar to the `Flatland2` protocol.  Each `Shapeland` session allows the client component to manipulate a scene graph fragment which is stitched into a global scene graph via `View/Viewport` connections.  The API consists of:
- methods to manipulate `Transforms` (`Transform`, `ReleaseTransform`, `AddTransformChild()`, `SetTransformContent`). 
- methods to create and manipulate "transform content".  There are (initially) two types of content:
    - `Viewport`, which is created via `Shapeland.NewViewport(ViewportToken)`. This allows `Scenic` to link the viewport to a corresponding view, analogously to `Flatland.CreateViewport(ViewportCreationToken)`
    - `LayerStack` which behaves similarly to the `Flatland2` layer stack.  In particular, `SetStackLayers` sets the list of layers in the stack, which are displayed in back-to-front order.

The main difference between `Flatland` and `Shapeland` is about layers.  In `Flatland` a layer describes how to composite image/pixel content with the layers beneath.  In `Shapeland` a layer is used to display a `Picture`, which is a representation of vector graphics shapes, fill styles, etc.  The API for creating/modifying pictures is TBD (in fact there may be multiple APIs, as long as what is specified can be rendered by the same backend.  For example, a "kaleidoscope" API might allow specifying reflection symmetries that apply to the vector shapes... because this all boils down to vector paths that can be flattened in the global scene graph).

## Major efficiency goal: efficient (near-optimal) damage rect computation.
The Scenic Shapeland renderer would follow a double-buffered strategy (or triple? if required for timing or some other reason perhaps discussed below) for rendering a frame.  Each frame it would either:
- regenerate the entire frame buffer, or when possible apply the following scheme...

The current frame is frame[N].  Before updating it to show frame[N] in pixel form, it contains frame[N-2]'s pixels.  To update efficiently:
- blit pixels from frame[N-1] -> frame[N], using the damage rects that were used to render frame[N-1]
    - this updates frame[N] to be pixel-identical to frame[N-1]
        - easily testible!
- redraw only the damaged rects using an efficient vector renderer like Spinel/Vello/Forma (we'll probably initially use Vello)

Then repeat: Frame[N+1] would use the same framebuffer image as Frame[N-1], which would be brought up to pixel-identicality with Frame[N] by blitting N's damaged regions, and then vector-rendering Frame[N+1]'s damaged regions.

In pseudocode:
```
Image A;
Image B;
Image* two_ago = nullptr;
Image* one_ago = nullptr;
Image* current = &A;

loop {
  two_ago = one_ago;
  one_ago = current;
  current = current == &A ? &B : &A;

  // Could expose this to allow others to invalidate for whatever reason
  bool needs_full_render = two_ago == nullptr;  // needn't check one_ago

  if (needs_full_render) {
    Render(current, [full_screen_rect]);
    // This isn't quite right because this guarantees that next loop iteration `two_ago == nullptr`,
    // which results in an endless loop of full-screen invalidations.  But on the other hand, we don't
    // want to blit the full-screen damage rect back into next-frame's `two_ago` (a.k.a. this frame's
    // `one_ago`).  We're not trying to solve the problem here, this is just a sketch to provide initial
    // motivation for Shapeland.
    one_ago = nullptr
  } else {
    Blit(from=one_ago, to=two_ago, rects=prev_damage_rects)
    DCHECK(PixelsMatch(one_ago, current));  // because 
    Render(current, current_damage_rects)
  }
}
```

This sketch omits where the damage rects come from.  Also, there may be a threshold where the damage is large enough that it's cheaper to set `needs_full_render = true` rather than doing fixup-blits from `one_ago` ->`two_ago`, especially if the damage rectangles overlap significantly (we want to minimize repeated blitting of the same pixels) 

### A bit more about damage rects/culling
- Can we structure the API such that it is both convenient to use and seldom-changing properties which, if unchanged in a frame, allow more efficient rendering?  I'm thinking of LOD/culling approaches used in game engines.  For example, if a picture has a bounding-rect that it is clipped to stay within, and this (transformed) bounding-rect is itself fully-clipped by something higher in the scene graph, then that picture does not need to be drawn at all that frame, even if something in the picture itself has changed.
- Do damage rects need to explicitly be part of the API?  Or when we specify a "path" (which we haven't discussed yet, but is common in 2D vector APIs) should we cache its bounds?

# Misc questions / future directions
- Do we actually need a LayerStack?  A picture is already gonna be a structured collection of vector drawing instructions, including transforms (we don't just want circles at the origin).  However, it's handy to be able to compose multiple separately-drawn pictures without incurring the global scene recomputation overhead that LayerStack is designed to avoid by avoiding mutation of the transform graph (thus allowing reuse of the global matrices etc computed for the previous frame).

## 2.5D vector scene graph with point lights and shadow
This is an idea I've had bubbling in my head for years, but haven't fully had time to explore
- scene consists of vector images on (to start with... this could maybe be relaxed at the cost of engineering complexity) parallel planes, each with a different elevation
- lights and camera are above the highest plane
- shadows are projected (using perspective projection) from vector geometry on higher plans onto lower planes.For a given light, a diffuse/specular lighting term is calculated for each pixel that is not masked by a shadow from a higher layer.  Layers are drawn front-to-back, so we don't spend cycles shading fragments that are occluded by a higher level.
- assume geometry is opaque, at first, to avoid implementing colored shadows
    - for solid color translucent geometry, colored shadows wouldn't be hard, but what if we wanted the shadow-caster to have a translucent gradient fill?
    - opaque shadow-casters can also be performance-optimized:
        - naive implementation could additively shade each (unoccluded by a higher layer) pixel for each light regardless of shadowed or not (the shadow would just have the additive factor multiplied by zero, or some fraction for partially-covered fragments at the shadow's boundary)
        - advanced implementation would avoid computing lighting for fully shadowed "pixels" (or more likely "tiles")
- smooth transitions between 2D and 2.5D:  Say we that some of the 2.5D geometry represents an application UI which can be zoomed into to be viewed in standard 2D full-screen mode.  In addition to specular/diffuse terms (note: lighting model TBD, this is just to get the idea across) there is an ambient term.  When animating the camera to show the UI in full-screen, the ambient term would animate up to 1.0 and the intensity of each light would animate down to 0.0.  Then, once the UI is in full-screen, switch to cheaper shaders that don't use lighting, and where the ambient term is implicitly 1.0 (nothing to multiply).
- To make it easy to author 2D geometry that can be lifted into 2.5D, require an opaque background shape. The client is allowed to draw whatever they want on top of it (which will appear in the same 2.5D plan, as though they "painted" on the background shape).  It is the opaque background shape that acts as the shadow-caster in the 2.5D scene, and also acts as a clip boundary for other vector geometry (so that the client can't draw stuff outside of the background, which then wouldn't participate properly in scene lighting)
    - I know I'm talking loosely about "shapes".  "Paths" will also be a term that we use, in the standard vector graphics way (specified by primitives like rects, circles, lists of boundary points that define piece-wise linear/quadratic/cubics, etc).  In addition to defining shapes in pictures, the same path representation would be used to define the background shape used for shadow-casting.

## Effects API
Renderers like Vello are moving toward having effects like blurs which apply to some content, and are composited together with other non-blurred content (TODO: look into current status and timeline).  Exposing this in Shapeland can of course be done within a picture.  However, a much cooler and more ambitious approach is to explore attaching "Effects" to scene graph nodes, which would apply to all nodes (and attached layers) beneath in the scene graph.  In this way, a Shapeland client like a window manager could blur content attached to the scene graph by "child" components.

There's a tradeoff with efficiency here, since IIUC partial sub-trees of the vector scene need to be materialized as pixels in order to apply standard blurring techniques (TODO: look into how Vello would do this), which works against the vision of optimal blitting/rendering of damage rects described above.  Still, having more knowledge about the path geometry compared to a purely image-based compositor might allow optimizations like:
- not materializng the whole image if only some parts are non-opaque
- only materializing tiles needed to compute a blurred tile within high-speed GPU cache, rather than flushing out the whole to-be blurred image.  Then once done with a tile, reuse it to render a different tile which is then input to the blur

This becomes quite complicated.  We don't want to implementment this at first, but rather flesh out this sketch and explore feasibility.  In addition to blurs, there is a taxonomy of other effects we might apply, which have different engineering tradeoffs.
- For example, "group opacity": say there's a list of opaque layers.  Applying opacity to each layer separately is not visual equivalent to 1) (conceptually) composing into a single layer, then 2) applying opacity to that layer.  Group opacity shares some characteristics of blur (it requires sub-composition before applying opacity), but is simpler in other ways (each pixel affects only the same pixel under it, it's not non-local like blurring)

## Integration with a Flatland-like image-based model.  
A scene graph might resolve to a mixed list of image-based and picture-based layers.  An unbroken run of picture-based layers can always be rendered into a single image, which can become an image-based layer which is trivially composed with other image-based layers in the usual way.
    - More sophisticated approachs can be used.  If a two runs of picture-layers LP1/LP2 interrupted by an image-layer LI1, but the bounds of LI1 does not overlap any pictures in LP1, then LP1 and LP2 can still be flattened together into a single image, rather than naively using two separate images.
        - Whether this is useful depends on expected workloads.  We won't rush to build this out (instead aiming for more visual impressiveness), but we don't want the design to preclude it either.


# Porting to Fuchsia
As mentioned above, this prototype should have the correct shape to easily be ported into native Fuchsia components.  However, whoever chooses to do this might want only a subset of the functionality.  In particular, the chosen renderer may have functionality that isn't readily available in Fuchsia, which will probably use the Forma renderer (since it will be undesirable to vendor new third_party crates just for an example).  It should also not be necessary to modify Forma, e.g. to support shadowing/lighting.  The goal would to demonstrate a multi-component vector scene graph with efficient rendering, in a minimal amount of code.

So, as we explore fancier stuff in this prototype, the design should be modular (perhaps taking cues from ECS design) so that its not tightly coupled for someone who wants to instantiate the architecture on Fuchsia.  The port might not use sub-crates as-is, but we probably want to write sub-crates in a testable, orthogonal way which *could* be used as-is if desired.

## A note on "prototype"
This is a prototype in the sense that it uses toy versions of various Fuchsia functionality.  However, we want to proceed methodically and with high engineering rigor.  We'll want to build the tooling that we e.g. need to do `DCHECK(PixelsMatch(...))` and so forth.  I don't want an AI to one-shot something that sort of works.  I want to collaborate on a plan, and OK each design before letting the AI implement.

# Technology choice
I think that Vello is the natural choice for this prototype, but I might be wrong?  

Engineering rigor was mentioned.  What choices should we make about CQ, etc?  We'll be using GitHub to host the code; I've been out of open source developement for a while, so we'll iterate on best practices.

# AND, GO!!!!
This is the prompt that tells the AI what to do with this.  The `plan/` directory is where we do our planning, TODOs and current working context go here.  The AI should read the background above, and form some high-level plans.  Don't go to the point of an implementable design.  We want to capture the background above in a less sloppy way, flesh out / correct / improve flow where obvious how to do so (as the user for clarification about how to proceed... we'll probably want a `skills/` directory to help define our interaction, including guidance about how to collaborate on designs, and how much control/oversight the user wants on the whole process).

Please ask any clarifying questions before proceeding.  This was getting a bit long, and I was impatient, so forgive me if there are e.g. sentences that end in the middle.
