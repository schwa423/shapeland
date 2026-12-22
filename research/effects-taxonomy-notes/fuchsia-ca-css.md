# Gatherer notes: fuchsia-ca-css

Area: Fuchsia Scenic/Flatland, Core Animation, and CSS/SVG filters as
restricted or declarative effect models. Gathered 2026-12-22.

Fuchsia checkout: the local Fuchsia checkout. Its HEAD commit is dated
Thu Dec 3 2026 (`git log -1 --format=%cd`), so it is 19 days old.
fuchsia.dev's `fuchsia.ui.composition` reference
(https://fuchsia.dev/reference/fidl/fuchsia.ui.composition, read
2026-12-22) lists the same methods as the checkout, including
Flatland2, LayerStack and TrustedFlatland. No effect has landed since,
but an Effects API is implemented and under review (section 1.5).
Path abbreviations: `FIDL/` = `sdk/fidl/fuchsia.ui.composition/`,
`FL/` = `src/ui/scenic/lib/flatland/`, `ESC/` = `src/ui/lib/escher/`.
Line numbers refer to the checkout.

---

## 1. Fuchsia Scenic / Flatland

### 1.1 The effects in the classic Flatland API (`FIDL/flatland.fidl`)

| Property | Where | Semantics | Notes |
|---|---|---|---|
| Translation, scale | `SetTranslation` 662, `SetScale` 680 | per Transform, cumulative | scale must be a positive normal float |
| Orientation | `Orientation` 30-35, `SetOrientation` 671 | quarter turns only | no arbitrary rotation, no skew, no Z (669) |
| Opacity | `SetOpacity` 685-697 | multiplied down the tree and applied to each child separately | the comment says explicitly that this is **not group opacity** (690-693) |
| Clip | `SetClipBoundary` 699-712 | integer axis-aligned Rect in local space, intersected with ancestors' clips; applies across session boundaries | rect clips only; each View is also clipped to its logical size (758-761) |
| Hit regions | `SetHitRegions` 784-830, `SetInfiniteHitRegion` 841 | rects, separate from content | |
| Image | `CreateImage` 905 (deprecated=33) | client sysmem buffer, zero-copy | at most one piece of content per Transform (848-851) |
| Sample region | `SetImageSampleRegion` 912-937 | float texel crop inside the image | |
| Destination size | `SetImageDestinationSize` 948 | size in the parent's logical space | |
| Blend | `BlendMode` 39-47 (SRC, SRC_OVER); `BlendMode2` 51-68 (REPLACE, PREMULTIPLIED_ALPHA, STRAIGHT_ALPHA) | replace or source-over only | no other blend modes |
| Image opacity | `SetImageOpacity` 975-981 | per image | |
| Flip | `ImageFlip` 82-95, `SetImageFlip` 989 | LEFT_RIGHT or UP_DOWN | |
| Filled rect | `CreateFilledRect` 1001, `SetSolidFill` 1016 | solid straight-alpha colour | |
| Viewport | `CreateViewport` 884 | embeds another session's View | |

Flatland has no rounded clip, mask, blur, filter, shadow, per-node
colour matrix, gradient or backdrop read.

### 1.2 Flatland2 (`FIDL/flatland2.fidl`, added=HEAD)

Per the file's git log, the protocol was added 2026-08-20, layer
stacks were implemented 2026-09-04, and `ResetLayerImage` was added
2026-11-05.
- **Why it exists** (259-291): visual properties lived on the image.
  That made some things impossible, for example showing two copies of
  one image with one of them flipped. Flatland2 moves flip, opacity,
  blend and sample rect onto a Layer. A Layer's image is meant to be
  swapped every frame while its properties are set rarely (298-304).
- **`LayerProperties`** (81-225):
  - geometry: `display_rect` (RectU), `sample_rect`, and `transform`
    (`FlipThenRotate`, 54-66, covering all 8 flip and quarter-turn
    combinations);
  - appearance: `opacity`, `blend_mode`, `color`;
  - hints: `hint_damage_rects`, `hint_visible_rects`;
  - `composition_mode`: INVISIBLE, IMAGE or SOLID_COLOR (68-79).
  Properties are sticky (83-88).
- **LayerStack**: at most 32 layers (32-34, 426-435). One stack can be
  attached to several Transforms (486-504).
- **REPLACE and opacity**: REPLACE holds only at effective opacity 1.0.
  Below that the layer is demoted to premultiplied source-over
  (139-145).
- **Hole-punch idiom, documented**: author alpha 0 in the content, use
  REPLACE, and leave opacity at 1.0 (143-145). The test at
  `FL/tests/global_resolved_layers_unittest.cc:1095-1099` pins that
  this writes {0,0,0,0} "for an underlay".
- **Deferred on purpose** (213-224): per-layer `colorTransform`, `luts`
  and `perFrameMetadata`, modelled on Android's AIDL composer
  `LayerCommand`. Android's HWC uses try-and-validate, falling back to
  CLIENT composition when a layer fails. Flatland must always succeed
  (by falling back to the GPU itself), so these fields will not be
  added until they are implemented. Inference: Flatland2 is modelled on
  the HWC layer.
- **Hints** (90-98) may be ignored. Wrong hints can leave stale pixels.
  The damage and visible hints are only validated and stored
  (`FL/flatland.cc:3367-3390`, `FL/flatland_session_types.h:146-147`).
  No engine code reads them (grep of `src/ui/scenic`).
- **`TrustedFlatlandFactory`** (`FIDL/trusted_flatland_factory.fidl`)
  offers scheduling options only:
  - `pass_acquire_fences` (23-27);
  - the `ReleaseImageImmediately2` eviction path (84-140).

### 1.3 Stated reasons for the restricted set

- RFC-0162 (`docs/contribute/governance/rfcs/0162_flatland.md`):
  - In Gfx, group opacity was "impossible" because it was unclear how
    to shadow a translucent group (32-33).
  - The display controller hardware "only understands rectangular
    layers". The 3D API "frustrates optimization attempts" (43-49).
  - Flatland mirrors the display controller API so that client buffers
    can go straight to the display (68-76).
  - Unknowns (108-112): clients may want effects "such as blur". The
    plan was to separate these costlier effects from display-capable
    ones. At the time, Flatland supported only display-capable
    operations.
- 2021 roadmap (`docs/contribute/roadmap/2021/flatland.md`): only 2D
  layers scaled and offset in X/Y. It plans to leave out group opacity
  "at first".
- `docs/concepts/ui/scenic/flatland/index.md:24-44`: "optimized for 2D
  rectangular layers only".

### 1.4 The engine flattens everything to a rect list

- All sessions flatten to one `ResolvedLayer` list per display
  (`FL/flatland_types.h:135-180`). Each entry has:
  - an `SrcToDest` (src texel rect, dest screen rect, `RotateFlip`;
    69-95);
  - a `multiply_color` carrying the effective opacity (164-168);
  - a blend mode;
  - an image or a premultiplied solid colour (149-158).
- Clips are applied analytically: the dest rect is intersected with the
  clip and the src UVs shrink in proportion
  (`FL/global_resolved_layers.cc:41-105`).
- This works only because global transforms are translation, positive
  scale and quarter turns (`FL/global_resolved_layers.h:52-61`). There
  is no stencil and no offscreen pass.
- Opacity is folded per rect (`global_resolved_layers.cc:300, 340,
  402-413`).

### 1.5 Direct to display vs GPU composition

- **Order of checks** (`FL/image_import/DESIGN.md:338-376`):
  1. Skip direct to display if config forces the GPU path.
  2. Check the hardware layer count.
  3. Check each image's display import.
  4. Validate the layout, usually from a cache
     (`src/ui/scenic/lib/display/coordinator_proxy/DESIGN.md:118-130`).
  5. Wait for imports, then commit.
- **All or nothing per frame**: too many layers sends the whole frame
  to the GPU (`FL/engine/display_compositor.cc:599-633`). A TODO at
  601-603 says mixing GPU composition and direct scanout in one frame
  is for "some day".
- **Layer mapping is 1:1**:
  - `SetLayerPrimaryPosition(transform, src, dst)` and
    `SetLayerPrimaryAlpha(blend, alpha)` (`display_compositor.cc:210-211`);
  - solid colours use `SetLayerColorConfig` (149, 189).
- **Fallback triggers** (`DESIGN.md:77-98`): too many layers, an image
  the display cannot scan out (the sysmem display branch was pruned),
  a layout the coordinator rejects, or a failed import. Every image
  therefore also gets a GPU import.

### 1.6 The Vulkan RectangleCompositor

- It composites axis-aligned textured rects into a premultiplied output
  (`ESC/flatland/rectangle_compositor.h:20-24`).
- Draw order (`rectangle_compositor.cc:184-237`):
  - opaque rects front to back, with depth write (early-Z rejection);
  - translucent rects back to front, depth test only.
- The shader (`ESC/shaders/flatland/flat_main.frag`) is a texture
  sample times a multiply colour, plus an optional gamma power.
- YUV content goes through immutable samplers
  (`FL/renderer/vk_renderer.cc:1355`).
- Pipelines are warmed at startup to avoid jank
  (`rectangle_compositor.h:109-111`).

### 1.7 Colour conversion

- Display-wide only: matrix·(pixel + preoffset) + postoffset
  (`FL/engine/color_conversion_state_machine.h:16-20`).
- Exposed through `fuchsia.ui.display.color/Converter`
  (`src/ui/scenic/lib/display/color_converter.h:19-34`), plus a
  `SetMinimumRgb` clamp (`display_compositor.cc:912-922`).
- The display controller applies it when possible
  (`display_compositor.cc:286-288, 677`).
- Otherwise the GPU applies it in a second subpass
  (`rectangle_compositor.h:67-100`).
- A state machine prevents applying it twice: the display controller
  keeps its state across frames, the GPU does not
  (`color_conversion_state_machine.h:34-67`).

### 1.8 Protected content and video

- Any protected layer switches the GPU path to protected render
  targets (`display_compositor.cc:304-308, 870-887`).
- Protected content in an unprotected target is drawn as black
  (`FL/renderer/renderer.h:148-149`).
- No special video overlay type exists. The underlay case is the
  Flatland2 alpha-0 idiom (1.2).

### 1.9 Gfx and what Flatland dropped

- **Removal dates**:
  - Gfx engine deleted 2023-10-03 (e55f7dfec90);
  - most of the `fuchsia.ui.gfx` FIDL deleted 2026-09-28 (5425ca22f73);
  - Escher PaperRenderer purged 2026-03-23 (2e19b25e78a). The commit
    message says Flatland does not depend on any of the purged
    features.
- Old FIDL read with `git show 5425ca22f73~1:sdk/fidl/fuchsia.ui.gfx/...`:
  - **Opacity**: `OpacityNodeArgsHACK` (nodes.fidl:60), `SetOpacityCmd`
    (commands.fidl:294).
  - **Clips**: `SetClipCmd` (406-432) was deprecated in favour of
    `SetClipPlanesCmd` (936), which takes 3D planes (convex clips).
  - **Shapes**: Rectangle, `RoundedRectangle` with per-corner radii
    (shapes.fidl:15-25), Circle, Mesh. A node paints only with both a
    Shape and a Material (commands.fidl:373).
  - **Lights**: ambient, directional, point.
  - **Shadows**: `ShadowTechnique` (renderer.fidl:15-31) offered
    UNSHADOWED, SCREEN_SPACE (the "Default"), SHADOW_MAP,
    MOMENT_SHADOW_MAP and STENCIL_SHADOW_VOLUME.
- The PaperRenderer config defaulted to `kNone` (paper_renderer_config.h
  at 2e19b25e78a~1, lines 34-35).
- Which shadow technique shipped is not established. From memory: the
  shadow volumes were used in demos. Unverified.
- No Gfx blur was found.

### 1.5 The Effects API (implemented, not landed)

Read 2026-12-22 from Fuchsia's public Gerrit: the change list, four
commit messages and `effects.fidl` at change 2009662. The shaders and
the engine code were not read. All of it may change in review.

- A stack of 16 changes, from 2008960 (step 010) to 2025542 (step 130),
  all open. The FIDL is https://fuchsia-review.googlesource.com/c/2009662.
  An earlier single change, 1974094 (2026-11-12), covers the same ground
  another way.
- **Gate**: a mix-in protocol `Effects` composed into `Flatland`, enabled
  by `TrustedFlatlandConfig.use_effects_api`; otherwise its calls close
  the channel.
- **Shape**: an effect is attached to a Transform, as clip and opacity
  are, and applies to all descendants, including other sessions' content
  through Viewports. One effect per Transform. The kind is fixed at
  creation; its parameters are sticky.
- **Kinds**: blur (sigma in local space; Gaussian or dual Kawase) and
  swirl. A closed list, not a filter graph.
- **Nesting**: allowed to depth 8; beyond it the input is drawn
  unmodified. An effect may always fall back to its unmodified input.
- **Opacity**: applied once to the output, so group opacity exists here.
- **Clips** at or above the Transform bound both input and output.
- **Content effect only**: it filters the subtree, not what is behind it.
- **Retention**: outputs are cached across frames and invalidated by
  image binding (step 060). Step 130 also keeps the flattened input and
  the downsample pyramid when only parameters change (an animated radius).
  Flatland1 content may show stale pixels, since it has no binding
  contract.
- **Display hardware**: change 1974094 also proposes offering effect
  groups to the display engine, with a hybrid path that renders only the
  effect's run on the GPU and scans out the rest.
- **Costs**: no measured time was found in what was read.

---

## 2. Core Animation

All pages below were read through
`https://developer.apple.com/tutorials/data/documentation/quartzcore/...json`
on 2026-12-22.

### 2.1 CALayer's fixed property set

| Property | Class | Notes (source page) |
|---|---|---|
| `opacity` | alpha | animatable; `shouldRasterize` does not bake it in |
| `allowsGroupOpacity` | group switch | groups only when opacity < 1, and "may reduce performance". Default comes from the Info.plist key `UIViewGroupOpacity`, true when linked with the iOS 7 SDK or later (calayer/allowsgroupopacity) |
| `cornerRadius`, `cornerCurve`, `maskedCorners` | rounded rect | rounds background and border. Contents and sublayers are clipped only with `masksToBounds`. `cornerCurve` (circular or continuous) needs iOS 13 (calayer/cornerradius, cornercurve) |
| `mask` | alpha mask layer | the mask layer must have no superlayer (calayer/mask) |
| shadow properties, `shadowPath` | drop shadow | default shape comes from the composited alpha. An explicit path is "usually" faster. The path is not implicitly animated (calayer/shadowpath) |
| `filters` | CIFilter list | not supported on iOS (calayer/filters) |
| `backgroundFilters` | backdrop filter | its extent is set by `masksToBounds`. Not supported on iOS (calayer/backgroundfilters) |
| `compositingFilter` | blend | CI composite-operation filters. Not supported on iOS (calayer/compositingfilter) |
| `shouldRasterize`, `rasterizationScale` | retained bitmap | the bitmap includes shadows and filters but not opacity (calayer/shouldrasterize) |
| `CAShapeLayer` | vector path | animatable: path, strokeStart/End (trim), lineDashPhase. Antialiased. Maps to screen space before rasterizing when possible; CI filters force rasterization in local space. "May favor speed over accuracy" (cashapelayer) |
| `CAGradientLayer` | gradient | not read (memory: axial, radial and conic types) |

On iOS, the only public backdrop blur is `UIVisualEffectView`
(memory for the API name).

### 2.2 The render server

- Core Animation Basics
  (https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/CoreAnimation_guide/CoreAnimationBasics/CoreAnimationBasics.html):
  - each layer caches its content as a bitmap (the backing store);
  - a property change only updates state;
  - moves, resizes, fades and rotations reuse the bitmap;
  - the render tree is private to Core Animation.
- Appendix B (.../AnimatableProperties/AnimatableProperties.html) lists
  27 animatable properties. They include:
  - geometry: transform, contentsRect;
  - shape and clip: cornerRadius, masksToBounds, mask;
  - shadows: all shadow properties, including shadowPath;
  - opacity;
  - filters, including filter sub-properties set through key paths;
  - backgroundFilters and compositingFilter, which animate with a
    CATransition fade.
  So on macOS a blur radius animates in the render server.
- Tech talk 10857, "Demystify and eliminate hitches in the render
  phase" (https://developer.apple.com/videos/play/tech-talks/10857;
  memory dates it to 2020). The app commits a layer tree. The render
  server then:
  - prepares it: compiles it into GPU ops and runs multi-frame
    animations;
  - executes it.

### 2.3 Offscreen passes: Apple's guidance

From the same tech talk:
- There are four offscreen classes: shadows, masks, rounded rects and
  visual effects.
- **Shadow**: the shape is unknown until the layer is drawn, so it
  renders offscreen. `shadowPath` fixes this. In the talk's example
  this saved 5 passes per cell.
- **Mask**: the whole subtree renders offscreen, then is copied back.
- **Rounded rect**: an offscreen pass is needed when the renderer lacks
  the corner shape. Prefer `cornerRadius` + `cornerCurve` +
  `masksToBounds` to a CAShapeLayer mask. Turn `masksToBounds` off when
  content cannot overflow, since it still costs a pass when there are
  sublayers. In the talk's example, the pass count went from 36 to 0.
- **Blur and vibrancy**: copy the backdrop out, apply the effect, copy
  it back.

CA guide, Improving Animation Performance
(.../ImprovingAnimationPerformance/ImprovingAnimationPerformance.html):
- Opaque layers skip blending.
- CAShapeLayer rasterizes its path at composite time, so complex paths
  and resizing cost. Several simpler stacked shape layers may be
  faster.
- With `shadowPath` set, the shadow is drawn and cached once.

### 2.4 CABackdropLayer (private, secondhand only)

- https://avaidyam.github.io/blog/2018/02/17/ (2018):
  - properties `groupName`, `filters`, `scale` (reduced sample
    resolution, e.g. 0.25) and `bleedAmount`;
  - it backs UI/NSVisualEffectView.
- A gist (https://gist.github.com/torarnv/8b915957196d1a88e6e2fa81c67be8cb)
  uses `groupName` to share one backdrop capture.

---

## 3. CSS and SVG filters (W3C)

### 3.1 Filter Effects 1 (https://www.w3.org/TR/filter-effects-1/)

The status is Working Draft (memory: 2018).
- **Filter functions** (§6.1): blur, brightness, contrast, drop-shadow,
  grayscale, hue-rotate, invert, opacity, sepia, saturate. Each is
  defined as an SVG filter equivalent (§13).
- **Primitives** (§9): feBlend, feColorMatrix, feComponentTransfer,
  feComposite, feConvolveMatrix, feDiffuseLighting, feDisplacementMap,
  feDropShadow, feFlood, feGaussianBlur, feImage, feMerge,
  feMorphology, feOffset, feSpecularLighting, feTile, feTurbulence.
  Light sources are in §11. Primitives form a DAG through
  in/in2/result.
- **Group and order** (§2): a filter applies to the element as a
  group. The order is filter, clip, mask, opacity. A filter creates a
  stacking context and a containing block, and does not change hit
  testing (§5).
- **Region** (§8): x, y, width, height default to -10%/-10%/120%/120%.
  `filterUnits` defaults to objectBoundingBox and `primitiveUnits` to
  userSpaceOnUse. The region is a hard clip.
- **Shorthand region** (§13.2): the user agent defines it to cover
  visual overflow.
- **Primitive subregion** (§9.4): defaults to the union of the inputs'
  subregions, and is a hard clip.
- **feGaussianBlur** (§9.14): edgeMode defaults to none. A three-box
  approximation is allowed when s ≥ 2.
- **Colour space**: `color-interpolation-filters` defaults to linearRGB
  (§10), but filter functions work in sRGB.
- **Interpolation** (§14.1): function lists interpolate per function.
- **Security**: with tainted inputs, timing must not depend on pixel
  values (§15.1, §15.4).

### 3.2 backdrop-filter (https://drafts.csswg.org/filter-effects-2/)

First Public Working Draft, 18 Nov 2026.
- **Backdrop Root** (§3): formed by the root element, filter,
  opacity < 1, mask or clip-path, backdrop-filter, a non-normal
  mix-blend-mode, or will-change on any of these. Transforms, z-index
  and fixed position do not form one. §3.1 gives the motivation:
  avoiding double-applied effects and the cost of nesting. The
  definition has no WG consensus yet.
- **Algorithm** (§2.1):
  1. Copy the backdrop between the Backdrop Root and the element,
     clipped to the element's transformed border box.
  2. Filter it.
  3. Invert the intervening transforms.
  4. Clip to the border box, including border-radius.
  5. Draw the element on top.
  6. Apply the element's own effects.
  7. Composite source-over.
- Blur uses mirror edges. backdrop-filter creates a stacking context.

### 3.3 Compositing 1 (https://www.w3.org/TR/compositing-1/, CRD 2024-03-21)

- **Blend modes**: 12 separable and 4 non-separable (§10).
- **Stacking and isolation**:
  - a non-normal mix-blend-mode creates a stacking context (§3.4.1);
  - in CSS every stacking context is an isolated group (§3.2);
  - in SVG, opacity, filters, 3D transforms (not 2D), blending and
    masking isolate (§3.3).
- **Porter-Duff** operators are defined (§9.1), but only canvas exposes
  them.

### 3.4 Masking 1 (https://www.w3.org/TR/css-masking-1/, CRD 2021-08-05)

- **clip-path** (§5.1): a basic shape, a geometry box or url(). It is a
  1-bit mask, with antialiasing allowed at the edge. It creates a
  stacking context, and clipped-out areas get no pointer events.
- **mask-*** (§7): image, mode (alpha or luminance), repeat, position,
  clip, origin, size and composite (add, subtract, intersect, exclude,
  mapped to Porter-Duff). mask-border is a nine-slice mask (§8). A mask
  creates a stacking context and does not change hit testing.
- **SVG `<mask>`**: maskUnits defaults to objectBoundingBox,
  maskContentUnits to userSpaceOnUse; the region defaults to
  -10%/120%.

### 3.5 opacity and stacking contexts

- CSS Color 4 §3.3 (https://www.w3.org/TR/css-color-4/#transparency,
  CRD 2026-12-17): opacity is a post-process on an offscreen render of
  the element as a whole. Opacity < 1 creates a stacking context.
- MDN's stacking-context list
  (https://developer.mozilla.org/en-US/docs/Web/CSS/CSS_positioned_layout/Stacking_context):
  - positioning: root; z-index on positioned, flex or grid items;
    fixed or sticky; top layer;
  - effects: opacity < 1; mix-blend-mode; transform, scale, rotate,
    translate and perspective; filter and backdrop-filter; clip-path
    and mask;
  - other: isolation; will-change; contain layout or paint;
    container-type size.

---

## 4. Fast paths and the restrictions behind them

| Model | Fast path | What makes it possible |
|---|---|---|
| Flatland | whole frame scanned out from hardware layers | rects only, quarter turns, rect clips, per-layer alpha, REPLACE/OVER only, layer count ≤ the display limit, display-compatible buffers |
| Flatland GPU | single pass, opaque rects front to back with early-Z | no group opacity, no masks, clips folded into UVs |
| Core Animation shadow | known `shadowPath`, cached | the app supplies the geometry |
| Core Animation rounded clip | `cornerRadius` + `masksToBounds` | rounded rects only; custom masks cost a pass |
| Core Animation rasterize | bitmap reused, opacity still free | content is static |
| CSS | everything is specified as offscreen groups; fast paths are up to the implementation (see `chrome`) | |

## Retention

- **Flatland**: it never rasterizes client content. It keeps:
  - client buffers, zero-copy (RFC-0162:86-87);
  - per-session scene snapshots;
  - the display controller config, which is stateful, so colour
    conversion persists across frames;
  - a cache of validated layouts;
  - pre-warmed pipelines.

  When the GPU fallback runs, it re-composites the full frame, with no
  damage tracking (the hints are unread). Opacity, transform, clip,
  flip and sample rect change without a client redraw; under direct
  scanout each is a config change. Flatland2's per-binding
  release_fence lets an image be swapped every frame
  (flatland2.fidl:342-361).
- **Core Animation**: keeps backing stores and the render tree. Every
  Appendix B property animates without an app redraw, including
  shadowPath, cornerRadius, mask and (on macOS) filter parameters.
  - `shouldRasterize`'s invalidation rules are not documented (memory:
    content or sublayer changes invalidate it).
  - With `shadowPath`, the shadow is cached once.
- **CSS**: the specs define no retention.
- **A cache removed for costing more than it saved**: none found. From
  memory: Apple advises against blanket `shouldRasterize`.

## Looked for and not found

- **Flatland**: rounded clip, blur, shadow, mask, group opacity,
  backdrop effects, per-node colour matrix (explicitly deferred),
  arbitrary rotation, partial overlay assignment (only a TODO), and any
  reader of the damage hints.
- **Fuchsia history**: the Gfx shadow technique that actually
  shipped.
- **Apple**: `shouldRasterize` invalidation rules, the number of passes
  per UIVisualEffectView, and the WWDC14 session 419 material (not
  fetched).

## Contradictions between sources

- Apple's availability metadata lists iOS 2.0+ for `filters`,
  `backgroundFilters` and `compositingFilter`, while each page's
  Special Considerations says they are not supported on iOS.
- RFC-0162 says Flatland supports only display-capable operations, yet
  the implementation always keeps a GPU fallback that does more:
  colour conversion and gamma.
- The 2021 roadmap planned group opacity for later. It has not
  arrived as of the checkout.

## Leads for other areas

- **android**: Flatland2 cites the AIDL `LayerCommand` and HWC's
  try-and-validate model. Contrast HWC's per-layer fallback with
  Flatland's all-or-nothing frame.
- **chrome**: the editor of Filter Effects 2 is from Chrome. Compare the
  Backdrop Root rules with cc's render-surface rules. CSS's effect
  order (filter, clip, mask, opacity) is a reference.
- **flutter-framework**: how Flutter on Fuchsia mapped its effects onto
  Flatland.
- **synthesis**: Flatland's quarter-turn and rect-clip restriction is
  what lets clips fold into UVs. Core Animation teaches the same lesson:
  give the compositor the geometry and the offscreen pass disappears.

## Where I stopped

Covered: all three areas, enough to answer the charter's questions at
the API and implementation level. I was writing this file when
interrupted.

Planned next, none started:
- the remaining WWDC material on blur pass counts: WWDC14 session 419,
  "Advanced Graphics and Animations for iOS Apps";
- Apple's `CAGradientLayer` and `maskedCorners` pages (JSON endpoint as
  above);
- the date and status header of Filter Effects 1;
- `docs/concepts/ui/scenic/frame_scheduling.md`, to confirm Scenic
  renders only on Present (that claim is currently from memory);
- RFC-0174 (scale in Flatland) for filtering and pixel-snapping rules.
