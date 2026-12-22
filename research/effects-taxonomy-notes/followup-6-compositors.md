# Notes: follow-up 6, what the compositors left open

Gatherer area: assignment 6 of `gap-pass.md`. Read 2026-12-22. Nothing was
built, run or measured. Extends `android.md`, `chrome.md` and
`fuchsia-ca-css.md`; corrections to them are gathered near the end.

**How things were read.** AOSP and Chromium files: the public source viewer's
pages, tags stripped, whole text. Specifications, Microsoft, Wayland, mailing
list and explainer pages: raw text, tags stripped. The Pixnapping paper: text
extracted from the PDF. No fact rests on a summarizing tool; web search was
used only to find addresses. **(inference)** marks what is mine.

**Abbreviations.** `FN`, `FB`: AOSP `platform/frameworks/native` and `base`, at
`refs/heads/android17-qpr2-release` ([17Q2]) unless said
(https://android.googlesource.com/platform/frameworks/native/+/refs/heads/android17-qpr2-release/).
`CR`: Chromium at `115c3d5631f3`
(https://chromium.googlesource.com/chromium/src/+/115c3d5631f3b63e49e54fce1cd94555dae36ba2/).
`FUCHSIA` at `e96bde933af` (2026-12-03), `FLUTTER` at `31362466` (2026-12-22),
`SKIA` at `152a825` (2026-12-10): checkouts.

**Words.** *Owner*: the party that asks for the effect. *Trust line*: the
boundary between two parties that do not trust each other (apps, origins,
sessions). *Pixel stealing*: learning another party's pixels through the time
an effect takes. *Clickjacking*: disguising another party's content so that the
user acts on it unknowingly.

## 1. Trust: an effect that reads pixels another party drew

### The rules, by how firmly they are established

| # | Rule | Who does it | Status |
|---|---|---|---|
| 1 | **Fixed effects may cross the trust line; programmable ones may not** | Android: any app may ask for a blur, a custom shader over what is behind needs the framebuffer-reading permission. Chrome: SVG filter graphs are no longer applied to cross-origin frames or plugins, the fixed filter functions still are | shipped |
| 2 | **The result goes to the display only.** The owner gets no pixels, and is told at most whether the effect is available | Windows, Android, Wayland | shipped or specified |
| 3 | **Clip the effect to its owner's own shape** | Android, Wayland | shipped or specified |
| 4 | **Limit how many such effects one screen honours** | Android: 10 blur requests from unprivileged owners, front-most first | shipped |
| 5 | **Black out protected and secure content before the effect reads it** | Android; Fuchsia for protected images | shipped |
| 6 | **The system may drop the effect at any time**, and the owner must look right without it | Android, Windows, Wayland, Fuchsia (in review) | shipped |
| 7 | **An embedded party's backdrop stops at its own root** | CSS draft; Windows' in-app backdrop brush | drafted; shipped |
| 8 | **Time must not depend on pixel values** | CSS | specified, but hardware breaks it: see below |
| 9 | **Damage is a channel too**: a repaint must not reveal what changed | HTML-in-canvas explainer | proposed |
| 10 | **Let the content's owner refuse** to be layered under or read | Pixnapping paper (as an allowlist); Windows has it for capture only | proposed |

Two separate harms drive these: **pixel stealing** (rules 1, 4, 8) and
**clickjacking** (rules 1, 3, 10). Rule 2 alone stops neither.

### Android

- **Who may ask.** `layer_state_t::sanitize` strips what a client lacks
  permission for: transforms that do not keep rectangles, trusted overlay,
  display decoration, out-of-process render buffers and others. **Blur radius,
  blur regions, corner radius and shadow are not among them**
  (FN `libs/gui/LayerState.cpp:613-717`).
- **The blur limit** (FN `services/surfaceflinger/CompositionEngine/src/Output.cpp:787-822`):
  - An owner is privileged if it holds any of `ACCESS_SURFACE_FLINGER`,
    `ROTATE_SURFACE_FLINGER`, `INTERNAL_SYSTEM_WINDOW`, `READ_FRAME_BUFFER`.
    None is open to ordinary apps: each needs at least the platform signature
    or a system role (FB `core/res/AndroidManifest.xml:6377, 7539-7591`).
  - Each background blur counts 1 and **each blur region counts 1**, because
    each region has its own radius. Layers are visited front to back, so the
    front-most 10 are kept and the ones behind lose their blur.
  - The count is across all unprivileged owners on one output, not per app. So
    one app can use up another's allowance (inference).
  - The comment gives the reason as compression side channels (b/399120953).
- **How the limit changed**, by reading the same file on each branch:

  | Branch | Counts | Privileged owners |
  |---|---|---|
  | `android16-qpr1-release` (:778-799) | a layer once, however many regions | counted and limited too |
  | `android16-qpr2-release` (:785-808) | every region | counted and limited too |
  | `android17-release` (:786-820) | every region | exempt |

  The first version's message calls 10 arbitrary
  (https://android.googlesource.com/platform/frameworks/native/+/20465375a1d0cb71cdb891235a9f8a3fba31dbf6,
  written 2025-05-15).
- **Clip.** The blur is clipped to the layer's rounded clip or its bounds. The
  comment says a client could otherwise ask for a larger region and let the blur
  escape its layer, "very bad for security"
  (FN `libs/renderengine/skia/SkiaRenderEngine.cpp:1466-1474`).
- **A custom shader that samples what is behind it** (`postProcessShader`)
  must be registered first, and registering needs `READ_FRAME_BUFFER`
  (FN `services/surfaceflinger/SurfaceFlinger.cpp:11353-11374, 11699`). So does
  asking for the brightness behind an area (`addRegionSamplingListener`,
  :11193-11207). **Android prices "run my program over others' pixels" the same
  as reading them.**
- **Protected and secure layers** are drawn black before composition when the
  output cannot show them (FN `services/surfaceflinger/LayerFE.cpp:241-262`), so an effect above reads black. Blur is not
  attempted at all with a sideband stream, or with protected content RenderEngine
  cannot render (`Output.cpp:1009-1034, 1605-1623`).
- **What the app learns**: `WindowManager.isCrossWindowBlurEnabled` and a
  listener, for the whole system. Settings and battery saver turn it off
  (FB `core/java/android/view/WindowManager.java`, about :1987-2061;
  `services/core/java/com/android/server/wm/BlurController.java`).

### The attack behind Android's limit

Pixnapping (CCS, October 2025; CVE-2025-48561), https://www.pixnapping.com:

- An app **with no permissions** stacks its translucent activities over a
  victim's window, isolates one pixel, enlarges it **with the window blur**, and
  times rendering through VSync callbacks. The compositor computes; the app only
  reads the clock.
- It works because GPU framebuffer compression takes a time that depends on the
  pixels (GPU.zip, below).
- Shown on Pixel 6 to 9 and Galaxy S25, Android 13 to 16: **0.6 to 2.1 pixels a
  second**, enough for a two-factor code in under 30 s on some phones.
- Reported 2025-02-24, first patch 2025-09-02, a workaround reported
  2025-09-08. A second patch was promised for December 2025.
- The authors' advice is not to chase the side channel, but to **keep an
  adversary from computing on a victim's pixels**: let an app restrict who may
  layer over it, as CSP `frame-ancestors` does, or hide sensitive content.

GPU.zip (IEEE S&P 2024), https://www.hertzbleed.com/gpu.zip/: integrated GPUs
from AMD, Apple, Arm, Intel and Qualcomm and a discrete Nvidia one were all at
least preliminarily affected. No vendor had committed to a fix.

### The web

- **Timing.** Filter Effects 1, section 15.1: the time of a filter operation
  must not depend on the values of tainted pixels; taint spreads through the
  graph. Section 15.2: `feDisplacementMap` with a tainted *map* passes its input
  through unchanged (https://drafts.csswg.org/filter-effects-1/, editor's draft of
  2026-12-22). **GPU.zip shows that constant-time shader code is not enough**,
  because the memory system's compression depends on the data (inference).
- **Clickjacking, new in 2026.** Section 15.5, merged 2026-09-22
  (w3c/csswg-drafts#13846): browsers should not apply SVG reference filters,
  through `filter` or `backdrop-filter`, to pixels of cross-origin or restricted
  frames or plugins. The published 2018 working draft lacks this.
- **Chrome's version.** "Disable SVG filters on plugins and
  cross-origin/restricted iframes", 2026-04-28, moved from M149 to M150
  (https://groups.google.com/a/chromium.org/g/blink-dev/c/_0VldHfyj8o). It names
  both motives. It reports that WebKit already did so for cross-origin frames.
  - **The frame is drawn unfiltered, not hidden**: the painter walks up the
    effect tree to the nearest ancestor with no reference filter and uses that
    effect (CR `third_party/blink/renderer/core/paint/embedded_content_painter.cc:154-215`,
    `paint_property_tree_builder.cc:205-245`). So other effects between the two
    may be skipped as well (inference).
  - Inside an SVG resource, where no effect can be removed, the frame is **not
    painted at all** (`embedded_content_painter.cc:86-95`).
  - Out-of-process frames and plugins always count as restricted (:60-73).
  - `blur()`, `brightness()`, opacity and the like still apply (inference from
    the code testing for reference filters only). They cannot be composed into
    logic; SVG graphs can: a published attack builds logic gates from them to
    read and answer a framed page's content
    (https://lyra.horse/blog/2025/12/svg-clickjacking/).
- **Backdrop.** Filter Effects 2 makes a document's root element always a
  Backdrop Root (https://drafts.csswg.org/filter-effects-2/), so an embedded
  page's backdrop filter cannot read its embedder (inference). The draft says the
  working group has no consensus on Backdrop Root yet.
- **Damage.** HTML-in-canvas, where a page could read pixels, leaves out
  cross-origin content, visited links, autofill, spelling marks and so on, and
  requires that *invalidation* not reveal them either
  (https://raw.githubusercontent.com/WICG/html-in-canvas/main/README.md:295-313).
- Chromium's threat model holds that coarser clocks have little lasting value as
  a defence (CR `docs/security/side-channel-threat-model.md`, updated 2021-04-27).
- SkSL across a process boundary is refused by the GPU service: `chrome.md`.

### Windows, Wayland, Fuchsia

- **Windows.** `CreateHostBackdropBrush` samples what is behind the *window*;
  the app cannot read the pixels back. The ordinary `CreateBackdropBrush` samples
  only the app's own tree
  (https://learn.microsoft.com/uwp/api/windows.ui.composition.compositor.createhostbackdropbrush).
  Acrylic falls back to a solid colour for a user setting, battery saver, weak
  hardware or high contrast
  (https://learn.microsoft.com/windows/apps/design/style/acrylic).
  **An app may put an effect graph over the host backdrop, but only from a closed
  library** (section 6). A window can keep itself out of *captures*
  (`SetWindowDisplayAffinity`), which the page says is no security guarantee.
- **Wayland.** `ext-background-effect-v1`: the client gives **only a region**,
  clipped to its surface. No radius: the algorithm is the compositor's policy. The
  client learns a capability flag that may be withdrawn at any time
  (https://wayland.app/protocols/ext-background-effect-v1). KDE's older protocol
  has the same shape.
- **Fuchsia, landed.**
  - Embedding a view gives no access to its content, and a parent may clip where
    its descendants draw and take input, to prevent clickjacking; details were
    left to later RFCs (FUCHSIA `docs/contribute/governance/rfcs/0147_view_system.md:183-192, 369-392`).
  - A child is deliberately not told how an ancestor scales it
    (`0174_scale_in_flatland.md:128-136, 268-278`, same directory).
  - A parent learns that the child has presented content, and a view reference,
    nothing more (`sdk/fidl/fuchsia.ui.composition/flatland.fidl`,
    `ChildViewWatcher`, :197).
  - Protected images are drawn solid black into an unprotected target
    (`src/ui/scenic/lib/flatland/renderer/renderer.h:148-149`).
- **Fuchsia, in review** (`followup-7-effects-api.md`). An effect covers
  descendants from other sessions; asking needs the *trusted* factory; kinds are
  a closed list; it may always be drawn as its unmodified input. So it follows
  rules 1 and 6, and gates the *owner* as well. **No text found on what an owner
  may learn or on how many effects are honoured.** Swirl moves another session's
  pixels while hit testing stays put: the shape of a clickjacking tool, resting
  wholly on trust in the owner (inference).

### What this means for a node over other components' subtree (inference)

1. Offer such a node closed kinds only: opacity, blur, colour adjustments. A
   custom shader belongs on content its own component drew.
2. Say in the API that the node may be drawn without its effect, and give no
   timing or success signal that depends on the content beneath.
3. Clip to the node's bounds, and count such nodes. Android's lesson is that the
   count has to be of *passes asked for*, not of layers.
4. **An ancestor's effect and a sibling's backdrop differ.** The ancestor already
   decides whether and where the child appears, so trust runs one way: Fuchsia's
   case and CSS `filter`. A backdrop reads from someone who agreed to nothing:
   Android's case, and where the attacks are.
5. **Content-dependent skipping is a timing channel**: reusing a cached blur when
   nothing beneath changed tells an owner who can time frames that it changed.
   No source was found weighing this for a compositor cache.

## 2. Android unknowns

### A cached set when only corner radius or shadow changes

The planner drops a cached set when a *compared* field of a layer changes
(FN `CompositionEngine/src/planner/Flattener.cpp:35-96`). **Corner radius,
shadow, border and stretch are not compared fields**
(`include/compositionengine/impl/planner/LayerState.h:566-600`). By reading,
not by test:

| Only this changes | Noticed? | Through |
|---|---|---|
| Shadow **length** | yes | the visible region is compared, and it includes the shadow's outset (`Output.cpp`, about :650) |
| Shadow **colour** | no | |
| Corner radius, rounded to rounded | no, with the public flag values | with `rounded_corner_opaque_optimization` it changes the opaque region, hence what is visible below; that flag's only value file is for `trunk_staging` |

So the cached buffer would keep the old corner until something else changed
(inference). In practice such an animation usually comes with a size or buffer
change. For a design: **derive the comparison from what the cached draw reads,
not from a hand-kept field list.**

### Who sets `blurThrottlingTargetFps`

- A hidden transaction call; 0 is off, and 1 to 29 is raised to 30
  (FB `core/java/android/view/SurfaceControl.java:4455-4473`).
- **SystemUI sets it, to 30, on the notification shade's window**:
  `BlurUtils.applyBlurThrottling`
  (FB `packages/SystemUI/src/com/android/systemui/statusbar/BlurUtils.kt:175-190`),
  offered through `window/ui/BlurChoreographer.kt:51, 208`.
- What *triggers* it was not found: no caller of the `BlurChoreographer` method in
  about ten likely files, nor in Launcher3's depth controller. The flag
  `lower_blur_fps` is on in the `cp4a` configuration.

### Whether HWUI repaints a backdrop filter for changes just outside it

**Yes, because it always repaints it.** A node with a backdrop filter adds its
whole bounds to the damage each time its tree is prepared, whatever changed; the
comment says it would otherwise take a wrong snapshot of earlier content
(FB `libs/hwui/RenderNode.cpp:280-284`). There is no widening by blur radius.

- Every drawn frame of that window therefore redraws the filter's bounds; a
  window that draws nothing pays nothing.
- **A gap** (inference): content between the damage edge and the blur radius is not
  redrawn, so the kernel reads last frame's *finished* pixels there, which may
  include things drawn above the filter.

## 3. Graphite on Android

- **Live on shipped phones: still not established.** Public values say yes for
  the compositor on Tensor G4: `graphite_renderengine_preview_rollout` is enabled
  and read-only in `cp3a`
  (`platform/build/release`, [17Q2]), and only `zumapro` opts in
  (https://android.googlesource.com/device/google/zumapro/+/refs/heads/main/device.mk:391-396).
  - `gs101`, `gs201` and `zuma` (Tensor G1 to G3) have no such line.
  - The tree for Tensor G5, tried as `device/google/laguna`, is not public
    (404).
  - No device dump or statement by Google that it is on was found.
- **Skia's own statements**
  (https://groups.google.com/g/skia-discuss/c/Pd92csb5o4o):
  2024-11-20, integrated in Android only in part, still in testing.
  2025-12-11, expected to work on Android with Vulkan 1.1, tested devices still being
  added; default in Chrome on the Mac. 2025-12-24, the native Vulkan backend will
  be kept for shipping code, the native Metal one for tests.
- **No published Graphite-against-Ganesh number on Android was found.** Google's
  figure of almost 15% is MotionMark on a MacBook Pro M3
  (https://blog.google/chromium/introducing-skia-graphite-chromes/): not to be
  carried over.
- Skia does collect such numbers: it runs performance jobs for Graphite (native
  Vulkan and through Dawn) on Pixel 5, 6, 7, 7 Pro, 9 and 11, the last on
  PowerVR (`SKIA/infra/bots/jobs.json`). The results were not reachable
  as a page.

## 4. Fuchsia

### How Flutter maps its layers onto Flatland

**It does not.** All in
`FLUTTER/engine/src/flutter/shell/platform/fuchsia/flutter/external_view_embedder.cc`:

- Everything Flutter draws between two embedded views is rasterized into **one
  frame-sized image**, one Flatland transform each (:385-450). The first blends
  as `SRC`, the rest as `SRC_OVER` (:414-417).
- Only embedded views get structure: translation and scale (:283-290), nested
  rectangular clips (:300-335), opacity (:343), size and inset (:360).
- What Flatland cannot say is **dropped without a report** (`ParseMutatorStack`,
  :611-670): rounded, superellipse and path clips become their bounding boxes; a
  backdrop filter over an embedded view is ignored. Rotation is not passed on.
- So no blur, shadow or group opacity ever reached Flatland from Flutter, and an
  opacity change inside Flutter's own content redraws a frame-sized image
  (inference).

### Which Gfx shadow technique shipped

**None: the product drew no shadows.** FUCHSIA git history:

| Date | Commit | What |
|---|---|---|
| 2019-02-20 | `d3cfdb970c2` | default changed from `SCREEN_SPACE`, by then broken, to `UNSHADOWED` |
| 2019-03-12 | `914c28fc2bc` | the debug key toggles only `UNSHADOWED` and `STENCIL_SHADOW_VOLUME`, the two that worked |
| 2020-04-11 | `bff0bd5e27b` | the way to change it from outside is removed |
| to 2023-05-09 | `1f8c1ae33ed` | the root presenter still sets `UNSHADOWED` explicitly, with full ambient light; then the file is deleted |

Stencil shadow volumes were real, but for debugging and benchmarks. What earlier
products showed before February 2019 was not traced.

## 5. Core Animation blur passes (iOS 8, 2014)

WWDC 2014 session 419, from an automatic transcript
(https://nonstrict.eu/wwdcindex/wwdc2014/419/, raw text). Figures may be
misheard. **OpenGL ES-era tile-based mobile GPUs; not evidence for today's.**

| Pass | Blur, dark style | Cost as described |
|---|---|---|
| 1 | draw the content | depends on the views |
| 2 | capture and downscale; how far depends on the hardware | constant, fast |
| 3 | horizontal blur | constant, small area |
| 4 | vertical blur | constant, small area |
| 5 | upscale and tint | the full area |
| 6, 7 | vibrancy: draw its content; filter and composite | the filter is expensive |

- **5 passes for a blur, 7 with vibrancy.** Dark uses the fewest; the counts of
  the light styles are not given.
- **Each pass switch leaves the GPU idle for 0.1 to 0.2 ms**: 0.4 to 0.8 ms for
  the blur, 0.6 to 1.2 ms with vibrancy, out of 16.67 ms.
- Full screen on an iPad Air: about 14.5 ms (light, dark), 18.15 ms (extra
  light), so the last misses 60 Hz.
- iPad 2 and iPad 3 **skipped the blur and kept only the tint**: a tested
  fallback, with the same legibility (compare rule 6).
- Only dirty regions are redrawn: a still backdrop is blurred once.
- Also: `shouldRasterize` caches are dropped after 100 ms unused, and a
  `shadowPath` avoids the offscreen pass a shadow otherwise needs.

## 6. Windows

- **DirectComposition's effects** (page of 2020-08-19): opacity and 3D
  transforms, and nothing else. An effect draws the visual's subtree to one bitmap
  first, so opacity is group opacity. Properties can be animated by the
  compositor (https://learn.microsoft.com/windows/win32/directcomp/effects).
- **Its successor, Windows.UI.Composition**, takes a *graph* over a **closed
  library**: 2D transform, blends, composites, colour adjustments, blur on a
  backdrop
  (https://learn.microsoft.com/windows/uwp/composition/composition-effects).
  - The graph is compiled once by a factory. Each property is either baked in or
    **declared animatable up front**: Impeller's idea of knowing every shader
    early, at the API level (inference).
  - An effect's inputs are surfaces and the backdrop, not another visual tree.
- **Chrome's design document exists**: "Gpu Off During Scroll", 2024-08-28,
  covering Android, Windows and Wayland
  (https://docs.google.com/document/d/1SQLpUG2FURAc6w93tqx_HmWFD52fJR7ZOEwDu4CIf_0,
  text export). It is a plan, with no measurements:
  - Decide overlays early, keep the decision between frames, and choose render
    passes at the same time, so content that scrolls together shares a surface.
    Target 3 or 4 surfaces.
  - A reader's comment: Windows hardware has 0 to 2 planes, assigned opaquely, and
    **a visual that moves loses its plane until it settles**. Another: Windows then
    delegated only the browser's own UI ("partial delegated compositing").

## Retention

- Android's planner compares a hand-kept list of fields, and misses corner radius
  and shadow colour (section 2).
- HWUI never reuses a backdrop filter's result across drawn frames; SurfaceFlinger
  may, for a set interval (`android.md`).
- Core Animation reused a blur whose backdrop was still, in 2014.
- Flutter on Fuchsia retains nothing in the compositor beyond whole images.
- Trust can *forbid* skipping work: see the last point of section 1.

## Contradictions between sources, and corrections to these notes

- **`verification.md` claim 32**, blur limit: right for Android 17. Add that each
  blur region counts, the front-most are kept, and in Android 16 privileged
  owners were limited too.
- **`android.md`, "Not established"**: four entries are answered or narrowed
  here (cached set, throttling, backdrop repaint, Graphite).
- **`fuchsia-ca-css.md` section 1.9** gives `SCREEN_SPACE` as the default, from
  the FIDL comment. The comment was out of date: it was `UNSHADOWED` from
  2019-02-20.
- **`chrome.md`** says no Windows design document was found: see section 6.
- CSS asks for constant time; GPU.zip and Pixnapping show that hardware does not
  provide it.
- Pixnapping's site says a workaround to the first patch exists. The code still
  has the same limit of 10, so either the second patch lies elsewhere or its
  part here is the region count; not established.

## Looked for and not found

- The second Pixnapping patch: no security bulletin page checked for 2025 or 2026
  names CVE-2025-48561, and the commit was not found.
- Any Android means for an app to forbid *layering or blur* over it. The
  tapjacking page offers touch filtering and `setHideOverlayWindows`, which cover
  touches and overlay windows
  (https://developer.android.com/privacy-and-security/risks/tapjacking).
- Apple's rule for a backdrop that reads another app's or process's pixels.
- WebKit's code for its cross-origin filter rule: only Chrome's account was read.
- A statement in Fuchsia on what an effect's owner may learn.
- A Chromium comment on `backdrop-filter` across frame boundaries in viz.
- The caller that turns blur throttling on.
- A Graphite and Ganesh comparison on any Android phone; proof of Graphite on a
  shipped one.
- Pass counts for the light blur styles, or any official figure after 2014.

**Not read**, because the sites' rules bar automated reading or the pages need a
script: Android's and Chromium's review and issue sites, freedesktop's GitLab,
WebKit's commit pages, NVD, Skia's performance dashboard.

## Leads for other areas

- One command on a Tensor G4 phone, `dumpsys SurfaceFlinger`, should settle which
  RenderEngine is live. It needs the hardware, not more reading.
- Whether compression can be turned off for the few targets that hold others'
  pixels, and what that costs on a tiler: a possible answer to rule 8. In Vulkan
  this is image compression control (memory); nobody was found doing it for this
  reason.
- `infra/bots/jobs.json` in Skia shows it tests on PowerVR (Pixel 11) as well as
  Mali and Adreno.
