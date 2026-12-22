# Effects taxonomy: gap pass (round 2, step 1)

Written 2026-12-22 against [the charter](../effects-taxonomy.md) and the
nine notes files in this directory, each read whole. This file lists what
is missing, what conflicts and what must be verified. It is not the
synthesis and it adds no research, apart from a few quick looks in the
checkouts to tell whether a gap is real (each is marked "quick look").

Conventions:
- `SKIA`, `FLUTTER`, `FUCHSIA` are the checkouts named in the README.
- A reference such as `android.md:253-262` is a notes file and its lines.
- **Scope ruling (owner, 2026-12-22, now in the charter's "Target
  platforms").** Devices that fall back to GLES are out of scope. What
  matters on Android is Vulkan: Skia Graphite on Vulkan first, Ganesh on
  Vulkan where that is what ships, Impeller on Vulkan. GLES facts in the
  notes are treated here as background, kept only where they explain a
  Vulkan or Metal number. No gap below asks about GLES behaviour, and
  GLES measurements are not in the verifier list except where a Vulkan
  conclusion leans on one. Windows numbers in `impeller-speed.md` are
  GLES through ANGLE and are background for the same reason.
- How a claim was read: **RAW** (a checkout file or a raw file fetched
  whole), **DATA** (raw data, with arithmetic by the gatherer), **FETCH**
  (through a summarizing fetch tool, as the notes say), **UNSTATED** (a
  web source whose reading mode the notes do not give; treat as FETCH),
  **MEMORY**.

---

## A. Coverage

C = covered, T = thin, M = missing, `-` = not that area's subject. The
section named is where the notes file covers it.

Column keys: SP `skia-paint`, SL `skia-layers`, ID `impeller-design`, IS
`impeller-speed`, FF `flutter-framework`, AN `android`, CH `chrome`, FC
`fuchsia-ca-css`, VE `vello`.

### A1. Part 1 effect classes

| Effect class | SP | SL | ID | IS | FF | AN | CH | FC | VE |
|---|---|---|---|---|---|---|---|---|---|
| Paint sources | C §1, §6 | T §2 (Shader, Image, Picture filters) | C §1 Gradients, Runtime effects | T §2a (gradient scenes) | T §1 (ShaderMask only) | T §1 (RuntimeShader, force dark) | C §1 PaintShader | T §1.1 (image, solid fill) | C §1 |
| Geometry modifiers | C §4, §5 | - | C §1 paths; §3 (no path effects) | T §2 (path scenes) | M | T §1 (one table row) | M | T §2.1 (CAShapeLayer trim, dash) | C §1, §2 |
| Coverage modifiers | C §3 (mask filters); AA T | C §3 clips; §1 coverage layer | C §1 clips, mask blur routes, MSAA, SDF | T §2a (`rrect_blur`) | C §1, §2 | C §1 outline clip; §3 corners | C §3 | C §1.1, §2.1, §3.4 | C §1 |
| Compositing | C §7 | C §1 | C §1 layers, blend modes | C §2a, §5 | C §1, §5 | C §1, §3 | C §2, §3, §4, §7 | C §1.1, §2.1, §3.3, §3.5 | C §1, §2 |
| Neighbourhood filters | T §6 | C §2 | C §1 Filters | C §2 (blur scenes) | C §1, §2, Retention | C §1 RenderEffect; §3 blur | C §1 PaintFilter, FilterOperation | C §3.1; T §2.1 | C §1, §2 |
| Colour transforms | C §2, §8 | T §2 (folding) | C §1 Filters; colour spaces M | T (one scene) | T §1 | C §1 force dark; §3 | T §1 (CSS list); §7 HDR | C §1.7, §3.1 | C §1 (mostly absent, stated) |
| Backdrop-reading | T §7 (dst read for blends) | C §1, §2 | C §1 Backdrop, §1b | C §2 issue table, §2c | C §1, §2, §5 | C §1, §3 | C §5, §8 | C §3.2; T §2.4 (secondhand) | C §1, §3 (absent, stated) |
| Elevation shadows | T (Gaussian colour filter, emboss) | C §4 | C §3 `drawShadow` | M | C §2 | C §2, §3 | **M** (only the usage figure, §9) | C §1.9, §2.1 | T §1 (blurred rrect only) |
| Text-specific | **M** | T §1 (LCD flag) | C §1 Text; Retention | T §2c (glyph preparation) | T §5 (peephole, shader text) | T §1 (one table row) | T §6 (LCD rules), §1 (slug ops) | M | C §1, Retention |
| Image sampling | C §1; Retention | T §5 | T §3 (cubic) | T §2 (resize) | M | T §2 (one line) | T §7 (nearest and overlays) | T §1.1 | C §1 |

The per-effect properties that Part 1 asks for (inputs, level, offscreen
or not, bounds growth, local or neighbourhood, commutes with transform,
clip, opacity) are written out only in `skia-paint.md` (the "Properties"
line closing §1 to §4 and §7). For layer-level effects (image filters,
backdrop, shadows), text and image sampling no notes file states them.
Bounds growth and offscreen need can be read off `skia-layers.md` §2 and
`chrome.md` §1, §8. What commutes with what must be derived by the
synthesis and labelled as derived.

### A2. Part 2, per-exemplar questions

| Question | Skia (SP, SL) | Impeller (ID, IS) | Vello (VE) |
|---|---|---|---|
| API for each Part 1 effect | C, with the holes of A1 (text, AA modes) | C ID §1, §3 | C §1, §2 "API shape" |
| Implementation: offscreen, single pass, CPU geometry | C SP §3 to §7; SL §2 table | C ID §1 | C §2 |
| What was traded and gained, authors' words | - | C ID §2 (FAQ, README, issues). Talks M (no transcript, ID:387) | T §3 (two blog posts) |
| Observed results | - | C IS §2a, §4a | - |
| Steady-state frame time against Skia | - | C for team devices only: Vulkan to 2024-07, iOS Metal to 2024-10, macOS Metal 2026. M after those dates on phones. GPU time M (IS:469-470) | - |
| Worst frame | - | C IS §2a, §3 | - |
| Startup | - | C IS §4, §4a | - |
| Jank removal or throughput | - | C IS:30-36, but it rests on DATA and on two inferences (section E) | - |
| Dated benchmarks, issues, talks | - | Benchmarks C, issues C, talks M, independent benchmark M (IS:474) | - |
| Skia effects it cannot express, cause, citation | - | C ID §3. The list of what the display list itself lacks is MEMORY (ID:329-335) | C §1 |
| Graphite, briefly | C SP "Graphite's answers"; SL §6. On Vulkan mobile T (only AN §4) | - | - |

### A3. Part 3, per-consumer questions

| Consumer | Exposes and restricts | Special cases and fast paths | How often used | Notes |
|---|---|---|---|---|
| Flutter framework | C FF §1, §2 | C FF §5; BackdropGroup §2 | **M** (FF:281-283) | |
| Android toolkit (RenderNode, RenderEffect, HWUI, Compose) | C AN §1, §2 | C AN summary table | **M**; Material 3 defaults as a proxy (AN:551-566) | |
| SurfaceFlinger, RenderEngine, hardware composer | C AN §3 | C AN §3 "three ways"; Planner | **M** | Behaviour on shipped builds not established (AN:670-672) |
| Chrome (cc, viz) | C CH §1, §2, §7 | C CH §3, §5, §7 | T CH §9: stylesheet use, not rendered use | box-shadow and text-shadow painting M |
| Fuchsia (Scenic, Flatland, Flatland2) | C FC §1.1, §1.2 | C FC §1.4, §1.5 | - | Flutter-on-Flatland mapping M; shipped Gfx shadow technique M |
| Core Animation | C FC §2.1 | C FC §2.3 | M | Blur pass counts M; `shouldRasterize` rules MEMORY |
| CSS and SVG | C FC §3 | see Chrome | T (via CH §9) | |

### A4. Standing retention question

| Area | Kept, keyed by, invalidated by | What animates without redoing work | Cache removed or restricted, and why |
|---|---|---|---|
| SP | C Retention table | C "What animates free" | T: restrictions visible in comments; history M (shallow clone, SP:534-535) |
| SL | C Retention table | T (two bullets) | T: GPU filter cache per evaluation, reason M; layer hoisting MEMORY (SL:189) |
| ID | C | C (ID:382) | C raster cache with reasons; two tessellation caches refused; originating change M |
| IS | C | T (inference, IS:463-465) | C (#131206) |
| FF | C | C §3 (`markNeedsCompositedLayerUpdate`) | C |
| AN | C | C (AN:589-594) | T: RenderEffect cache gate has a reason; removal of HWUI's old caches has none found |
| CH | C | C (CH:644-647) | C (rounded-corner mask textures) |
| FC | C | C | M (none found) |
| VE | C | C (nothing animates free) | T: strip-caching recordings removed, reasons M (VE:187) |

### A5. Target platforms

GLES is left out as a column (scope ruling).

| Area | Desktop against mobile tiler kept apart | Metal | Vulkan | Cost of an extra pass | Destination read | MSAA resolve | Vulkan pipeline caches | What compositor and hardware composer take over |
|---|---|---|---|---|---|---|---|---|
| SP | M | C (fetch, text-only cache) | T (persistent storage) | M | C §7 | M | C | - |
| SL | M | T | T (one line) | M (only: a copy read flushes the draw list) | C §6 | T | T | - |
| ID | C §1b | C | C | T (scattered figures) | C | C mechanism; numbers T | C | - |
| IS | C | C | C to 2024-07, raster-thread CPU time only | M on Vulkan (IS:537-540) | T | T | T (no measurement) | - |
| FF | M | T (partial repaint) | M | M | M | M | M | T (platform-view mutators) |
| AN | all mobile | - | C §4 | M (source comments only) | C | C (avoided; one figure) | C | C §3 |
| CH | T §7 "Mobile" | T (CALayer path) | C (driver lists) | M | T | C rules; no numbers | M | C §7 |
| FC | M | - | T (§1.6) | T (Core Animation pass counts) | M | M | T | C (display controller) |
| VE | M | M | M | M | M | M | T | - |

Reading of A5: the mechanisms are covered for Impeller, for Android's
compositor and for Chrome. **No notes file has a measured cost on a
Vulkan tile-based GPU for an extra pass, a resolve or a destination
read**, and Skia Graphite's Vulkan backend, which the owner ranks first,
is described only by a few lines in `android.md` §4.

---

## B. Gaps, as follow-up briefs

Each brief stands alone. "Feeds" names the Part 4 question. Rank is
**needed** (the synthesis would otherwise leave a named Part 4 question
open or rest it on inference) or **nice** (fills a table cell or an
aside).

Standing rules for every follow-up gatherer: write only your own notes
file in `research/effects-taxonomy-notes/`; no git command that changes
anything; build and run nothing; every fact with a URL or a checkout path
and line; "(memory)" on anything from memory; at most one short quotation
a source; say how each web page was read (raw or through a summarizing
tool); GLES fallback behaviour is out of scope; do not read the private
directory, any `names.local.tsv`, or Spinel and its sort library in the
Fuchsia checkout.

### Assignment 1 (needed): how often each effect is used

Confirms the gatherers' candidate: no notes file has measured use. The
only figure is `chrome.md` §9 (share of page loads whose stylesheets
name a property, 2026-12-20).

**Question.** For each Part 1 effect class, how often do real UIs use
it? Produce proxies, each labelled with what it counts.

**Why.** Part 3 asks for it for every effect. Part 4's API-shape choice
turns on which effects are common enough to be a node property and which
are rare enough for an escape hatch.

**Where to look.**
1. Skia's pipeline lists, recorded from real use. Tally by effect:
   `SKIA/tests/graphite/precompile/ChromePrecompileTest.cpp` (1,093
   lines; the labels of pipelines observed in Chrome),
   `AndroidPrecompileTest.cpp` (1,891 lines) and
   `AndroidPaintOptions.cpp` (1,797 lines) in the same directory (quick
   look: all three exist). Also Chromium's
   `gpu/command_buffer/service/graphite_precompile.cc` and Android's
   `frameworks/native/libs/renderengine/skia/compat/GraphitePipelineManager.cpp`.
2. The web: HTTP Archive's Web Almanac, CSS chapter, latest year
   (share of pages, and the breakdown of `filter` and `backdrop-filter`
   by function); chromestatus feature counters, if any count rendered
   use rather than declaration.
3. Flutter's own widgets: in `FLUTTER/packages/flutter/lib/src/material`,
   `cupertino` and `widgets`, which built-in widgets create which effect.
   Quick look, files containing the name: `Opacity(` 50 in material and
   16 in cupertino; `BackdropFilter` 1 and 4; `ShaderMask` 0 and 0;
   `ClipRRect` 6 and 0; `drawShadow` 3 and 0. Separate what is on by
   default from what an option turns on.
4. Android: the same tally over Compose Material 3
   (`frameworks/support`, `compose/material3`) for `graphicsLayer`,
   shadow, blur and clip, and over SystemUI for
   `setBackgroundBlurRadius` and blur regions.

**Sufficient.** One table an ecosystem: effect, count or share, what the
number counts (pipeline shapes, stylesheet declarations, built-in
widgets), source, date. A sentence on what none of them measures (draws
a frame, pixels covered). "None found" where a source has nothing.

### Assignment 2 (needed): Vulkan on mobile tile-based GPUs

Three parts; one gatherer if time allows, else split 2a from 2b and 2c.

**2a. Vendor guidance on costs.** *Question:* what do GPU vendors and
Khronos say, with numbers where they give them, about (i) an extra
render pass and its load and store operations, (ii) MSAA resolved in the
tile against resolved explicitly, and transient attachments, (iii)
reading the destination: input attachments and `subpassLoad`,
`VK_EXT_rasterization_order_attachment_access`, dynamic rendering local
read, a copy, (iv) pipeline creation and `VkPipelineCache`? *Why:* the
charter's "Target platforms" asks for these costs for every effect; all
three gatherers who looked found none measured (ID:428-431, IS:537-540,
AN:676-677, CH:710-712). Part 4's "what it costs" for any option that
adds passes rests on them. *Where:* Arm's Mali best-practices guide
(developer.arm.com); the performance samples in
github.com/KhronosGroup/Vulkan-Samples (render passes, MSAA, subpasses,
pipeline cache, layout transitions: each has a write-up, several with
measurements on phones (memory)); Qualcomm's Adreno developer guide;
Imagination's PowerVR performance recommendations; Android's Vulkan
pages on developer.android.com; Samsung's developer pages on Vulkan
(memory). *Sufficient:* a table by topic and vendor: the rule, any
number with device and date, the URL. Kept apart by vendor. "Nothing
stated" where so.

**2b. Skia on Vulkan for tilers, Graphite first.** *Question:* how are
Graphite's and Ganesh's Vulkan backends set up for a tile-based GPU: load
and store choices, MSAA (in-pass resolve, memoryless attachments,
`VK_EXT_multisampled_render_to_single_sampled`), destination reads, how
many passes one layer plus one blur costs, which path-rendering strategy
is picked with sample count 1? *Why:* the owner's first-ranked Android
path is described only at `android.md:473-490` and `skia-layers.md:151-155`.
Part 4 needs the same table for Graphite that `impeller-design.md` §1b
gives for Impeller. *Where:* `SKIA/src/gpu/graphite/vk/VulkanCaps.cpp`
(destination read near :1439; coherent reads :290-301),
`VulkanRenderPass.*`, `VulkanGraphicsPipeline.*`,
`SKIA/src/gpu/graphite/RendererProvider.h:41-73`,
`SKIA/src/gpu/graphite/Caps.cpp:430-438`,
`SKIA/src/gpu/ganesh/vk/GrVkCaps.cpp:400-428` and its
`onGetDstSampleFlagsForProxy`. *Sufficient:* one table, rows as in
`impeller-design.md:198-206`, columns Graphite Vulkan and Ganesh Vulkan,
each cell with file and line; plus the pass count for "saveLayer with a
blur" and for "backdrop blur", read from code and labelled so.

**2c. Presenting damage on Android Vulkan.** *Question:* can a Vulkan
renderer on Android redraw only the damaged part of a frame? Does HWUI's
buffer-age partial update (AN:144-149) apply on its Vulkan path? Does
Chrome's partial swap apply over Vulkan with SurfaceControl? Why has
Impeller none on Vulkan (ID:206, ID:432)? *Why:* Part 4 asks how each
effect widens damage; that matters only where damage can be presented,
and damage rects are the project's main efficiency goal
(`plan/background.md`, "Rendering strategy"). *Where:* AOSP
`frameworks/base/libs/hwui/renderthread/VulkanSurface.cpp` and
`VulkanManager.cpp` (buffer age, `VK_KHR_incremental_present`); Chromium
`components/viz/service/display_embedder/` (the Vulkan output device and
its partial-swap capability);
`FLUTTER/engine/src/flutter/shell/gpu/gpu_surface_vulkan_impeller.cc`;
flutter/flutter issues on partial repaint with Vulkan. *Sufficient:* for
each of the three: yes or no, the mechanism, file and line, and any
stated reason for a no.

### Assignment 3 (needed): caches that were added and then removed

**Question.** For each cache below, when was it added, when removed or
restricted, and what reason did its authors give?

**Why.** The charter's standing question asks for exactly this. Spinext
keeps rasters across frames; Part 4's "whether retained coverage stays
valid" has one close precedent, and its reasons are unread.

**Where to look.**
1. **Vello's strip-caching recordings** (the closest precedent). Added by
   github.com/linebender/vello PR #1137 (merged 2025-08-13), removed by
   PR #1611 (2026-04-29 to 05-04); VE:187. The reasons are in a Zulip
   thread linked from #1611 (xi.zulipchat.com; it needs a browser that
   runs scripts). Read also the review comments on both PRs and the
   retained-texture item of issue #1491.
2. **Skia's layer hoisting**: `GrLayerHoister`, `GrLayerCache`, removed
   about 2016 (memory, SL:189). Find the removing change on
   skia-review.googlesource.com or in github.com/google/skia history.
3. **Skia's GPU image-filter result cache**, now a new transient cache an
   evaluation (SL:170, :188). Search skia-review for
   `kDefaultTransientSize`.
4. **HWUI's old caches** (TessellationCache, PathCache and others;
   AN:606-612): the deleting commits under `frameworks/base/libs/hwui` on
   android.googlesource.com and their messages.
5. **Impeller**: the engine change that first made `EnableRasterCache()`
   return false (ID:365).

**Sufficient.** A row a cache: added (date, change), removed (date,
change), the stated reason paraphrased, or "no reason stated". For Vello:
whether the cost was memory, invalidation, API burden or too little gain;
whether replay under integer translation ever landed; whether a
replacement is planned.

### Assignment 4 (needed for the tables; small): holes in the taxonomy

**4a. Text in Skia.** *Question:* how does Skia draw and retain text, as
an effect class? Which sub-run kinds exist (direct mask, transformed
mask, distance field, path) and what selects each; what a slug or text
blob keeps across frames and which transforms invalidate it; when LCD
text is dropped (layers, blends, non-opaque targets); how a mask filter
or a shader on text is done; colour glyphs that are themselves effect
graphs. *Why:* the Skia cell of the text row is empty (A1); every other
renderer's text handling is in the notes. Part 4 asks whether retained
coverage stays valid, and glyph retention is the one place every renderer
retains coverage. *Where:* `SKIA/src/text/gpu/` (quick look: it holds
`SubRunContainer.cpp`, `SubRunControl.cpp`, `Slug.cpp`,
`StrikeCache.cpp`, `TextBlobRedrawCoordinator.cpp`, `SDFMaskFilter.cpp`),
`SKIA/include/core/SkSurfaceProps.h`. See also this repo's
`research/app-ui-framework-text.md` to avoid repeating it.
*Sufficient:* the text row of Part 1 for Skia and a retention row (kept,
keyed by, invalidated by), with file and line.

**4b. Shadows in Chrome.** *Question:* how does Chrome draw CSS
`box-shadow` and `text-shadow`, and its own UI shadows? Which Skia call,
which fast path, anything composited or retained? *Why:* box-shadow is
on 81.9% of page loads (CH:623), the most used pixel-spreading effect in
the notes, and `chrome.md` has no line on how it is drawn. *Where:*
`third_party/blink/renderer/core/paint/box_painter_base.cc` and the
shadow code beside it; `ui/compositor_extra/shadow.cc` and
`ui/gfx/shadow_util.cc` (nine-patch shadow layers with a cache
(memory)). *Sufficient:* CSS to Skia call for outer and inset shadows,
conditions of the fast path, what is retained, with lines.

**4c (nice).** Skia's anti-aliasing modes on Vulkan (Ganesh: coverage,
MSAA, dynamic MSAA; Graphite: analytic shapes, tessellation with MSAA,
atlas), one paragraph with sources. Can be folded into 2b.

**4d (nice).** Image sampling retention: mip generation and Chrome's
image decode cache (`cc/tiles/gpu_image_decode_cache.cc`).

### Assignment 5: Impeller on Vulkan, what is left

**5a (needed to attempt; may end in "none exists").** *Question:* is
there any same-device comparison of GPU time or energy, Impeller against
Skia, on a Vulkan phone? *Why:* every Impeller-against-Skia number in the
notes is raster-thread CPU time (IS:96-101); the Skia runs record a GPU
time of 0. Whether Impeller's MSAA and extra passes cost GPU time on
tilers is the half of the owner's speed question the notes cannot answer.
*Where:* Flutter's summarizers under
`FLUTTER/packages/flutter_driver/lib/src/driver/` (what GPU metrics exist
and for which renderer); the dashboard at flutter-flutter-perf.luci.app
for any GPU metric with a non-zero Skia series before 2024-07;
flutter/flutter issues with GPU profiler captures or power figures;
third-party posts that name device and backend. *Sufficient:* any figure
with device, backend, version and date; or the list of searches made and
"none exists", so the synthesis can say so plainly.

**5b (nice).** The two talks without transcripts (YouTube `vd5NqS01rlA`,
`gKrYWC_SDxQ`; ID:387): the authors' words on trade-offs. Needs a browser
that can show a transcript.

**5c (nice).** Whether building a pipeline variant causes visible jank on
Android Vulkan (ID:429): issue search for the trace event
`PipelineVK::Create`. The thread question is contradiction C2, for the
verifier.

### Assignment 6 (nice to have): compositor residue

1. **Trust across components.** What do compositors restrict when a
   node's effect reads pixels another party drew? The notes hold three
   data points: Android limits blur requests and clips blur to the layer
   for a side channel (AN:348-351), CSS requires filter timing not to
   depend on tainted pixels (FC:327-328), Chrome's GPU service refuses
   shader source from renderers (CH:84-86). Feeds Part 4 "on a node over
   a subtree other components contributed". This is the item here nearest
   to "needed". *Where:* the Android bug cited at `Output.cpp:820` in the
   17 QPR2 branch; Filter Effects 1 §15; Chromium's backdrop-filter
   security notes. *Sufficient:* a short list of rules with sources.
2. **Graphite on Android, narrowed.** The notes already establish: HWUI
   is Ganesh (AN:455); RenderEngine is Graphite on Vulkan on Tensor G4 by
   public flag values only (AN:456); Chrome's Graphite is off by default
   on Android (CH:535-537). Left open: whether it is live on shipped
   devices, and any published Graphite-against-Ganesh number on Android.
3. **Windows.** Chrome's delegated-compositing design document (CH:717)
   and DirectComposition's own effect set, as one more fixed-property
   compositor.
4. **Core Animation blur pass counts**: WWDC 2014 session 419 (FC:437-439).
5. **Android unknowns** (AN:664-677): what a cached set does when only
   corner radius or shadow changes; who sets `blurThrottlingTargetFps`;
   whether HWUI repaints a backdrop filter when content changes outside
   its bounds but inside the blur radius.
6. **Fuchsia**: how Flutter on Fuchsia mapped its layers onto Flatland
   (`FLUTTER/engine/src/flutter/shell/platform/fuchsia/`), and which Gfx
   shadow technique shipped (FC:204-205).

### Candidates confirmed, narrowed or dropped

| Candidate from the gatherers | Outcome |
|---|---|
| No measured use of effects | Confirmed. Assignment 1 |
| No GPU-time comparison, Impeller against Skia, on Vulkan phones | Confirmed. 5a, bounded |
| Costs of a pass, a resolve, a destination read on mobile tilers | Confirmed. 2a, with 2b for Graphite |
| Why Vello removed strip caching | Confirmed, and the most relevant retention precedent. 3 |
| Core Animation blur pass counts | Confirmed, nice. 6.4 |
| Windows delegated-compositing design | Confirmed, nice. 6.3 |
| Graphite on Android | Narrowed. 2b (how it is built) is needed; 6.2 (is it live) is nice |
| Who calls `ScaledBackdropLayer` (SL:229) | Dropped: answered by CH:266-268 (viz); see C19 |
| How Skia inside viz reads the destination on Android Vulkan (CH:713-714) | Dropped as a gap: AN:484-490 answers it, subject to verification (D39) |
| GLES questions: share of devices without offscreen MSAA, the explicit-resolve path on mobile, re-measurement after the GL state fix | Dropped by the scope ruling |

---

## C. Contradictions

"Check" names what the verifier should open.

**Between notes files**

1. **Is there a team statement that Impeller has no raster cache by
   design?** IS:480-481 lists one as not found. ID:352 reports the
   statement in flutter/flutter #131206 (2023-07-24); FF:258-268 reports
   it too, with a second in PR #122787 (2023-03-21). IS:453 itself cites
   #131206 for "not ported". Check #131206 and #122787.
2. **Which thread builds a pipeline variant on Vulkan?** ID:187 and
   ID:240-241: built synchronously on the calling (raster) thread since
   engine PR #52375 (2024-04-28). IS:48: compiled asynchronously on a
   worker, the draw blocking on a future; IS:50: PR #180022 (2026-01-09)
   reorders the compile queue. Check
   `FLUTTER/engine/src/flutter/impeller/renderer/backend/vulkan/pipeline_library_vk.cc:150-202`
   and `entity/contents/content_context.cc:129-220` at HEAD.
3. **Compute shaders.** IS:66: the 3.13 release post credits compute
   shaders for the gallery gain on iPhone 11. ID:55, :62, :68: compute
   tessellation was used only in tests and was removed 2024-05-06. Check
   the 3.13 post and engine PR #39543.
4. **Source of the Rive figures** (43.7 ms, 10.6 ms, Skia 5.1 ms).
   ID:67: issue #134432, 2024-04-02, iPhone 12 mini. IS:253: issue
   #143077, 2024-02 to 05, devices "Pixel 7 Pro, iPhone 12 mini". Check
   both issues for device and backend.
5. **Blur downsample factor.** ID:120: by 1 to 1/16. IS:524: 1/8 (engine
   PR #50363). Check `gaussian_blur_filter_contents.cc`.
6. **What ends a render pass in Impeller.** IS:427-430: each backdrop
   and each filtered saveLayer ends the pass. ID:103 and ID:144: a
   saveLayer is its own offscreen target; only a backdrop read (or an
   advanced blend without fetch) flips the pass. Check `canvas.cc`
   around :1850-1990.
7. **MSAA on intermediate targets.** IS:84: 3.35 removed MSAA from
   intermediate targets. ID:35: 4x MSAA on offscreen passes wherever
   supported; ID:215: blur passes are single-sample; IS:264 (2026-09,
   after 3.35): 280 resolves a frame from mask and colour passes. Check
   which targets the 3.35 change covers.
8. **Shapes with an analytic blur.** IS:431-433: rect, rrect,
   rsuperellipse. ID:125-128 and :137-138: also circle, plus a mesh route
   for convex paths since 2025-12-23. IS:256 lists #169423 (asymmetric
   rrect) as open; the mesh route may have closed it.
9. **SDF default.** IS:439-440: on for Windows and Linux. ID:36: on for
   macOS, Windows and Linux; opt-in on iOS and Android.
10. **Framebuffer fetch and the last backdrop.** IS:428-430: fetch is
    used only for the last backdrop with a single pass. ID:144, :215:
    the last backdrop filter lets the frame continue onscreen, and fetch
    is needed only if advanced blends follow.
11. **The raster-cache experiment's numbers.** ID:358-360: scroll 2.5 ms
    worse from CPU command encoding; textfield worst frame 325 ms better.
    IS:354: "about 250-325 ms", and the 2.5 ms is p90. FF:263-264: about
    2.5 ms, about 325 ms, no percentile. Check #131206 and engine PR
    #43897.
12. **Issue behind backdrop sharing.** FF:90 names #131568 as the
    motivating issue and FF:137-139 names #131567 as the six-backdrop
    benchmark; ID:214 gives the measurement to #131567; IS:255 gives the
    fix to #156455 and PR #157278. Check which issue says what.
13. **Graphite's destination-read strategies.** SP:274-276: framebuffer
    fetch, else a texture copy. SL:151-152 and AN:484-486: Vulkan reads
    an input attachment. Quick look:
    `SKIA/src/gpu/graphite/ResourceTypes.h:59-67` has four strategies
    (copy, a not-yet-used texture sample, read from input, fetch), so
    SP's two-way statement is incomplete. Line numbers also differ for
    the Vulkan choice (`VulkanCaps.cpp:1445` against `:1439`).
14. **Elevation shadows by backend.** AN:189-190, :320-321, :544: the
    usual rounded-rect shadow is one analytic draw, in HWUI and in
    RenderEngine alike. SL:131-133: that analytic op is Ganesh's; Graphite
    has no `drawShadow` override, and the tessellation cache exists only
    when Ganesh is compiled in. AN:456 puts RenderEngine on Graphite on
    Tensor G4. So on Graphite the shadow is a mesh or a blur. AN:186-187
    states the tessellation cache without that condition. Check
    `SKIA/src/utils/SkShadowUtils.cpp:352-388` and for any `drawShadow`
    under `SKIA/src/gpu/graphite`.
15. **Who uses the scaled backdrop layer.** SL:214 guesses Flutter (not
    verified). CH:266-268: viz uses `SkCanvasPriv::ScaledBackdropLayer`.
    Check for any use in `FLUTTER`.
16. **Mirror tile mode in Skia's blur.** SL:205: a TODO says mirror is
    unsupported, code defers it, untested. CH:265-266 and :282: viz
    composes a crop with mirror for backdrop filters, shipped in M129.
17. **Size of the precompile lists.** SP:461-471: Chrome 38 cases for
    some 250 observed pipelines; Android over 300 pipelines. AN:527-531:
    RenderEngine keeps 24 paint combinations. The units differ (cases,
    combinations, pipelines); reconcile before quoting any.
18. **Destination reads on Imagination GPUs.** ID:234: Impeller finds its
    input-attachment read broken on all PowerVR and disables it. AN:486-489:
    Graphite treats reads as coherent without a barrier on ARM and
    Imagination. Two renderers, opposite conclusions about one vendor.
    Check `workarounds_vk.cc:14-26` and `VulkanCaps.cpp:290-301`.
19. **Adreno and Vulkan.** CH:541-542 reads Chrome's rule as "only the
    Adreno 630 with a new driver"; ID:253 and IS:312 have Impeller
    refusing Vulkan on Adreno 650 and older. The Chrome sentence is
    ambiguous (only that model allowed, or only that model restricted).
    Check `ui/gl/gl_switches.cc` and `CheckVulkanCompatibilities`.
20. **MSAA on tilers, by exemplar.** Not a conflict of fact, but the
    synthesis must not merge them: Impeller renders with 4x MSAA
    everywhere (ID:35, :285); Android's RenderEngine sets Graphite's
    sample count to 1 (AN:473-477); viz render passes are never
    multisampled (CH:563-566); Ganesh's memoryless MSAA attachments
    helped on ARM and hurt on Adreno (AN:478-481).
21. **Redrawing the backdrop against storing MSAA.** ID:213: the code
    says a redraw is faster and lighter. ID:214: an outside measurement
    on an iPhone 13 Pro found the redraws about 80% of frame time and
    store-and-reload faster; a team member could not reproduce it.
    FF:137-140 repeats the finding from a search summary. Check #131567.
22. **Impeller partial repaint.** FF:178-188: Impeller repaints partially
    when damage is at most 70%, and a later engine PR #161626 moved it to
    a full-size onscreen (date unknown, from a search summary), which
    would make the reason given in the code comment stale. ID:206, :366:
    Metal only. Check `compositor_context.cc:199-224` and PR #161626.

**Dates and versions**

23. **Android default.** ID:291-292: default since 3.27 (README); the FAQ
    still says opt-in as of 3.22. IS:108-110, :158-162: the lab's
    flagless Android benchmarks switched on 2024-07-26 (master). IS:545-546:
    that date is inferred from traces. The 3.27 post is 2024-12-11
    (IS:75).
24. **Desktop default.** ID:293 and IS:86: 3.47 (2026-08). IS:384-385:
    the Windows trace switched in June 2026, inferred.
25. **Two Android snapshots.** AN:9-15: unlabelled facts are from a
    public `main` of 2025-03 (Android 16); `[17Q2]` facts are from a
    branch of 2026-11. Unlabelled statements that the newer branch
    changes: corners forcing client composition (AN:232-236), the client
    composition rule (AN:228 against AN:218-219), blur results not shared
    across layers or frames (AN:322-327 against AN:346, :352-356).
26. **Filter Effects 2.** FC:332 gives "First Public Working Draft, 18
    Nov 2026" for a drafts.csswg.org address, which hosts editor's
    drafts; FC:337-338 says the Backdrop Root has no working-group
    consensus; CH:258-263 has Chrome shipping it in M76 (2019). Check the
    status line of the page. FC:301 dates Filter Effects 1 from memory.
27. **Skia milestone dates.** SP:11-15: calendar dates for milestones are
    from memory. SL:162: the Chromium blog (2025-07-08) ties the
    MotionMark gain to M133 to M134.
28. **Line numbers for the same fact.** `config.gni` for the slim build:
    ID:351 (:26-31), IS:452 (:67), FF:257 (:66-67).

**Inside one notes file**

29. `android.md`: the stretch row says uniform scale is "just a matrix"
    and, in the next cell, that it still needs a layer (AN:39); the
    summary still lists the matrix as the fast path (AN:547); the
    gatherer's correction is at AN:628.
30. `android.md`: the hardware-acceleration table says `setMaskFilter`
    is never accelerated (AN:86), from a page whose other rows date from
    before HWUI moved to Skia. Probably stale (memory); check before the
    synthesis repeats it.
31. `vello.md`: the too-narrow blurred rect is "sparse" at VE:60 and
    "CPU" at VE:247; bounds are 2.5 sigma at the pin and 3 sigma upstream
    (VE:137-138).
32. `impeller-speed.md`: IS:71 reports the 3.22 post's claim (better on
    average, p90, p99) and IS:141-143 the dashboards (p90 worse in most
    windows). The gatherer flags it at IS:491-494.
33. `impeller-design.md`: the FAQ's "< 50" shaders against 47 fragment
    and 17 vertex files counted (ID:186); the path-effect comment cites
    an issue that does not say what the comment says (ID:403).
34. `chrome.md`: the fast-rounded-corner conditions appear twice, once
    from round 1's summary (CH:154-158) and once exact (CH:160-166). Use
    the second.
35. `fuchsia-ca-css.md`: RFC-0162 says Flatland does only what the
    display can; the engine's GPU path also does colour conversion and
    gamma (FC:446-448, the gatherer's own note).

---

## D. Claims for the verifier

Most load-bearing first. Claims read as FETCH, UNSTATED or MEMORY come
first within each group. Reading modes are as the notes state them:
`impeller-design.md:15-18` (GitHub through a summarizing tool);
`chrome.md:3-7` (round 1 summarized, round 2 raw at one commit, every
line number from round 2); `impeller-speed.md:91-101` (dashboards as raw
data, medians by the gatherer); the other files do not say how web pages
were read.

**Impeller against Skia: speed**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 1 | Pixel 7 Pro, gallery transitions, 2023-10 to 2024-07: Impeller Vulkan at parity to 22% better on average, p90 from 4% better to 19% worse, p99 about half, worst frame much better | IS:123-145 | flutter-flutter-perf.luci.app, JSON endpoint | DATA. Re-query two windows; confirm which trace is which backend |
| 2 | The dashboards' "Skia" traces became Impeller on Android about 2024-07-26 and on iOS by 2024-10-16, so no Skia baseline exists on phones after that | IS:106-119 | Trace convergence; devicelab task files; PR #183663; `FLUTTER/.ci.yaml:3382,3392` | DATA and RAW; the switch date is inferred (IS:545-546) |
| 3 | At the switch, on the lab's low-end phone: animated opacity 3.8x worse, colour filter and fade 2.7x, backdrop grid 2.1x; gradients 1.8x better, cubic paths 1.5x better | IS:158-186 | same | DATA. That the phone was on Vulkan is inferred (IS:149-151); verify its GPU and backend |
| 4 | The metric is raster-thread time in `GPURasterizer::Draw`, not GPU time; Skia runs record GPU time 0 | IS:96-101 | `FLUTTER/packages/flutter_driver/lib/src/driver/timeline_summary.dart:48,88-120` | RAW |
| 5 | Metal. iPhone 11: Impeller ahead on average in 2023 to early 2024, 1.3-1.7x behind from 2024-02 to 2024-10, worst frame 3.6-12x better throughout. macOS with an explicit Skia baseline: average at parity (2026-12), p99 about 3x better | IS:201-234 | dashboards; PR #183663 | DATA; the cause of the February 2024 step is unknown; iPhone averages may include waiting for the display (gatherer's reading) |
| 6 | Team claims: gallery average raster "around half" of Skia's on iPhone 11 (3.13, 2023-08-16); Vulkan better on average, p90 and p99 (3.22, no numbers); FAQ: faster on worst frame and on average, undated | IS:65, :71, :74; ID:284 | flutter.dev release posts; `FLUTTER/docs/engine/impeller/docs/faq.md:239-240` | UNSTATED for the posts; RAW for the FAQ |
| 7 | Rive scene: 43.7 ms before stencil-then-cover, 10.6 ms after, Skia 5.1 ms | ID:67; IS:253 | flutter/flutter #134432 or #143077 (C4) | FETCH |
| 8 | Vulkan, low-end phone. First frame: 403 ms on Skia, 1,029 ms after the switch, 539 ms in 2026-12. Whole-process memory at the switch: lower on Impeller in three of four lab tests | IS:378-408 | dashboards; `perf_tests.dart:2376-2378` | DATA |
| 9 | The only Vulkan user report with numbers shrank on retest and did not reproduce in profile builds (Adreno 702) | IS:261, :340-343 | flutter/flutter #192364, #148493 | UNSTATED |
| 10 | Six backdrop blurs on an iPhone 13 Pro: backdrop redraws about 80% of frame time; storing MSAA was faster; the team could not reproduce it | ID:214 | flutter/flutter #131567 | FETCH |

**Why Impeller has no raster cache**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 11 | The team had decided not to port the raster cache; faults listed: heuristics blind to sampling cost and memory, unpredictable frame times, unmaintainable weights; numbers from disabling it on Skia | ID:352-361; FF:258-266; IS:354, :453 | flutter/flutter #131206; engine PRs #43897, #44026 | FETCH (ID); UNSTATED (FF, IS). See C1, C11 |
| 12 | Every Impeller surface returns false from `EnableRasterCache()`; the slim build compiles the cache out | ID:350-351; FF:252-257; IS:452 | `FLUTTER/engine/src/flutter/shell/gpu/gpu_surface_metal_impeller.mm:372-374` and the Vulkan and GL siblings | RAW |
| 13 | The full rationale is on an internal page; a team member called the stance flexible (2025-01-30); earlier intent was to make the cache less necessary (2022-06-30) | ID:362-364 | flutter/flutter #111691, #106839 | FETCH |
| 14 | Two tessellation caches were written and not merged: one took a static-path benchmark from 6.35 to 0.67 ms on an iPhone 13 Pro; reviewers feared cliffs when paths animate | ID:372-373 | engine PRs #44390, #50503 | FETCH |
| 15 | The one cross-frame effect cache Impeller has is for blurred text, added 2025-03, with repeated key fixes; its own comment says it is not substantially faster than Skia | ID:344, :375; IS:458 | `text_shadow_cache.h:52-69,127-147`; PRs #166228, #177140, #191325 | RAW for the header; FETCH for the PRs |

**Impeller's gaps: fundamental or unprioritized**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 16 | Runtime-generated shaders that fuse arbitrary stages are the one fundamental gap; a team member called runtime generation a poor fit (2023-09-27) | ID:324 | `faq.md:254-262`; flutter/flutter #115794 | RAW; FETCH |
| 17 | What the display list cannot express on either engine (drop shadow, displacement, lighting, merge, tile, arithmetic, magnifier, convolution filters; table and luma colour filters; path effects; noise and picture shaders) | ID:327-335 | `FLUTTER/engine/src/flutter/display_list/effects/*.h` | **MEMORY**. Check the headers |
| 18 | `drawShadow` lacks the ambient part by a chosen approximation (2022-08-17), not by design; its spot light radius is 1 where Skia's side passes 1.33, from an integer division | ID:308, :317-319 | engine PR #35426; `dl_dispatcher.cc:868-930`; `dl_canvas.h:215-216`; `dl_sk_dispatcher.cc:355` | FETCH for the PR; RAW for the code; no issue found for the radius |
| 19 | Cubic sampling: unprioritized (open since 2022-11); path effects: a decision of scope, and the cited issue does not contain the "will not" of the code comment | ID:309-310, :321-322, :403 | flutter/flutter #115794, #126673; `paragraph_skia.cc:47-53` | FETCH; RAW |
| 20 | No analytic AA on arbitrary paths: path coverage comes only from MSAA samples; desktop adds SDF shapes on top | ID:35-43, :325 | `content_context.cc:539-541`; docs.flutter.dev/perf/antialiasing | RAW; the verdict is inference |

**What each system retains**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 21 | Skia keeps no layer contents across frames, and on GPU no image-filter results (a new transient cache an evaluation) | SL:168-170 | `SkCanvas.cpp:1072-1098`; `GrImageUtils.cpp:749`; `graphite/TextureUtils.cpp:748` | RAW |
| 22 | A Graphite Recording replays only under an integer translation and a clip. Ganesh caches blurred path masks only for axis-aligned matrices; Graphite's rrect blur needs one parameter-free table; Graphite marks path-effect output volatile and never caches it | SP:323, :325, :333, :347, :351-355 | `SKIA/include/gpu/graphite/GraphiteTypes.h:136-144,159-164`; `GrBlurUtils.cpp:1160-1230`; `AnalyticRRectBlurMask.cpp:202-215`; `graphite/Device.cpp:1680-1681` | RAW |
| 23 | In Graphite a missing pipeline blocks the frame, with no fallback; persistent pipeline storage exists for Vulkan only; precompile needs effects declared as structure with values elided | SP:410-459 | `PipelineManager.cpp`; `VulkanSharedContext.cpp:135-239`; `include/gpu/graphite/precompile/` | RAW |
| 24 | Impeller keeps pipelines, glyphs, render-target allocations, decoded images and text shadows; never tessellations, layer contents, filter results or backdrops | ID:339-348 | as listed there | RAW; "not kept" is an absence, so spot-check |
| 25 | Flutter's Skia raster cache: keys, the three-frame threshold, children cached before filtered output, opacity never cached itself | FF:214-249 | `FLUTTER/engine/src/flutter/flow/` as listed | RAW |
| 26 | In viz, non-root pass contents are kept and redrawn only inside their damage on every platform; a surface can move or fade without its pass being redrawn; no cache of a filtered backdrop. A `backdrop-filter` blur animates on the compositor; a `filter` blur does not | CH:292, :323-330, :347-380, :656 | `direct_renderer.cc:877-903,1136-1175`; `damage_tracker.cc:465-489`; `compositor_animations.cc:84-90,451-468` | RAW (round 2) |
| 27 | HWUI keeps a hardware layer and re-renders only its damaged rect; keeps a RenderEffect's output keyed by surface generation, filter and clip; keeps no backdrop-filter output | AN:153-159, :573-575 | `RenderNode.cpp`, `SkiaPipeline.cpp`, `BackdropFilterDrawable.cpp` | UNSTATED; no line numbers for these |
| 28 | SurfaceFlinger: an identical client-composition request is not redrawn; cached sets flatten inactive layers and are a device opt-in; a throttled blur may be reused stale | AN:304-309, :352-356, :377-387 | `Output.cpp:1473`; `SkiaRenderEngine.cpp:1509-1600`; `SurfaceFlinger.cpp:566` (17 QPR2) | UNSTATED |
| 29 | Vello: strip-caching recordings added (PR #1137, 2025-08) and removed (PR #1611, 2026-05); nothing rendered is kept across frames; the GPU renderer renders every layer to an intermediate texture | VE:106-107, :187, :195 | `vello_cpu/CHANGELOG.md` 0.0.8; `vello_common/src/record.rs:1-30` | RAW for the pin; upstream through the raw host |
| 30 | Core Animation keeps a bitmap a layer; with `shadowPath` the shadow is cached; `shouldRasterize` keeps shadows and filters but not opacity; on macOS filter parameters animate in the render server | FC:228, :237-252, :284 | Apple documentation JSON; Core Animation guide | UNSTATED; the last point is derived from the animatable-property list |

**Android hardware composer**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 31 | The composer HAL can express, a layer: buffer or solid colour, three blend modes, plane alpha, frame and crop, flips and quarter turns, z, colour matrix, brightness. It cannot express a corner radius, a non-rectangular clip, a shadow, a blur, an arbitrary transform or a shader | AN:253-262 | composer3 AIDL: `LayerCommand.aidl`, `Composition.aidl`, `DisplayCapability.aidl` | UNSTATED. "Cannot" is an absence; read the three files whole |
| 32 | Rounded corners, shadows, blur and the newer properties force GPU composition, with three exits for corners: hole punch through a cached set, corners drawn by the app (17 QPR2), not inheriting corners that do not touch | AN:230-246, :285-299, :403-413 | `OutputLayer.cpp:1178`; `LayerSnapshotBuilder.cpp:455`; `Flattener.cpp` | UNSTATED; flag values are public-config only (AN:17-22) |
| 33 | Backends: HWUI is Ganesh, on Vulkan on Pixels; RenderEngine defaults to Ganesh GL and is Graphite on Vulkan on Tensor G4 by public flags; Chrome's Graphite is off by default on Android | AN:453-459; CH:535-546 | `Properties.cpp:211-263`; `SurfaceFlinger.cpp:967`; `gpu_finch_features.cc:403-413` | UNSTATED (AN); RAW (CH). Shipped builds may differ (AN:670-672) |
| 34 | Chrome hands SurfaceFlinger buffers only: no opacity, corners, blur or shadow; rounding is a hole punch drawn by Skia | CH:456-468 | `gl_surface_egl_surface_control.cc:342-493` | RAW (round 2) |

**Flatland and Flatland2**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 35 | Flatland: translation, positive scale, quarter turns; opacity that is explicitly not group opacity; integer rect clips; replace or source-over; no rounded clip, mask, blur, filter, shadow or backdrop read | FC:23-40 | `FUCHSIA/sdk/fidl/fuchsia.ui.composition/flatland.fidl` | RAW |
| 36 | Flatland2: properties move onto a layer; REPLACE is demoted below opacity 1; the documented underlay idiom is alpha 0 with REPLACE; colour transform, lookup tables and per-frame metadata are deferred on purpose; damage and visible hints are stored and never read | FC:42-79 | `flatland2.fidl:81-225,259-304`; `flatland.cc:3367-3390` | RAW; "never read" is a grep |
| 37 | Direct scanout is all or nothing a frame; the GPU path composites the whole frame with no damage tracking; the reasons for the restricted set are in RFC-0162 | FC:87-97, :131-134, :412-413 | `display_compositor.cc:599-633`; RFC-0162 | RAW |

**Vulkan on mobile**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 38 | Impeller on Vulkan reads the destination through an input attachment with a self-dependency, keeps colour attachments in the general layout, and disables this on Adreno 630 and older and on all PowerVR | ID:228-235 | `render_pass_builder_vk.cc:200-298`; `workarounds_vk.cc:14-26` | RAW |
| 39 | Graphite on Vulkan always reads from an input attachment, taken as coherent on ARM and Imagination; Ganesh's memoryless MSAA gained 50-60% on ARM and regressed on Adreno; RenderEngine sets sample count 1 | AN:473-490 | `SKIA/src/gpu/graphite/vk/VulkanCaps.cpp:290-301,1439`; `GrVkCaps.cpp:400-428`; `GraphiteGpuContext.cpp:50-52` | RAW for Skia; UNSTATED for AOSP. See C13, C18 |
| 40 | Impeller has no partial repaint on Vulkan: every frame redraws everything on Android | ID:206, :366 | `gpu_surface_vulkan_impeller.cc:77,132,254` | RAW |
| 41 | Chrome's damage rule: a pixel-moving backdrop filter whose rect meets damage beneath it adds its whole rect; a colour-only one adds nothing | CH:592-599 | `cc/trees/damage_tracker.cc:520-531,199-226` | RAW (round 2) |

**Usage**

| # | Claim | Notes | Cited source | Read as |
|---|---|---|---|---|
| 42 | Share of page loads whose stylesheets use: opacity 86.6%, border-radius 85.9%, box-shadow 81.9%, filter 56.9%, clip-path 48.6%, backdrop-filter 40.4%, mix-blend-mode 12.4% | CH:622-628 | chromestatus.com/data/csspopularity, 2026-12-20 | UNSTATED |

42 claims; 26 to 30 and 35 to 37 can be sampled rather than checked in
full if time is short.
Contradictions C1 to C22 are additional work for the verifier.

---

## E. Inferences that read like findings

Keep each labelled as an inference in the synthesis.

**impeller-speed**
- The missing raster cache is the cause of the 2-4x regressions at the
  switch (IS:188-195). The gatherer marks it; no source states it.
- The lab's low-end phone runs Vulkan by default (IS:149-151).
- p90 values near 16.5 ms on the iPhone mean the raster thread was
  waiting for the display (IS:222-224).
- The dates of the Android and Windows default switches (IS:384-385,
  :545-546).
- Users' Vulkan memory reports concern offscreen targets the lab tests do
  not exercise (IS:405-408).
- Animating opacity or transform re-renders the subtree every frame
  (IS:463-465).
- "The cost centre is the count and size churn of offscreen passes, not
  shader count" (IS:527-528).

**impeller-design**
- The immediate-mode Canvas replaced a retained pass tree about 2024
  (ID:31, memory).
- Stencil-then-cover removed the need for the compute tessellator
  (ID:70-72).
- Clip anti-aliasing comes only from MSAA (ID:81).
- AA edges are flattened to one colour at a pass break (ID:213); the
  pass count of a backdrop blur (ID:215) is read from code.
- "The weakest hardware gets the most passes"; only the Adreno entry of
  the fallback table comes from how an effect is done (ID:259-268).
- In the verdict table: a second draw would supply the ambient shadow;
  the missing ambient explains #149757; `transparentOccluder` is
  harmless; cubic sampling and dashing would fit the design (ID:317-327).
- The pattern "keeps what has a stable identity, avoids caches whose hits
  depend on content staying still" (ID:377-380).

**skia-paint, skia-layers**
- The first frame of a fade can need a second pipeline (SP:50-58).
- Perlin tables can only miss the cache (SP:332).
- An API with open-ended graphs cannot be precompiled from a list
  (SP:477-480): a consequence drawn by the gatherer.
- With framebuffer fetch, only non-rrect mask blurs and picture shaders
  force offscreen work at the paint level (SP:521-522).
- A blur with sigma above 4 costs log2(sigma/4) downsample passes plus
  one or two blur passes (SL:87).
- Damage under a backdrop region is its clip grown by the kernel (SL:95).
- In Graphite each layer is its own render pass (SL:149); Graphite-only
  builds re-tessellate shadows every draw (SL:133).
- Cross-frame hits in the raster image-filter cache are rare (SL:169).
- Layer hoisting existed and was removed about 2016 (SL:189, memory).

**flutter-framework**
- Damage under a backdrop blur depends on content beneath (FF:176-177):
  a reading of the diff code, well supported.
- The children-then-output caching order is "the blur radius animates
  but content does not" path (FF:237-238).
- The date of `ImageFilterConfig` (FF:78, memory).

**android**
- The public release configuration is what 17 QPR2 ships (AN:20-22);
  flags with no value file are "apparently off" (AN:360, :365-366); "by
  public values" RenderEngine is Graphite on Tensor G4 (AN:456).
- RenderEffect wraps Skia image filters one to one (AN:79-82, memory);
  Android 9 made the Skia pipeline the default (AN:94-95, memory).
- The usage column of the summary table (AN:541, :547, :548) is memory.
- "The usual Material case is a single analytic draw" (AN:189-190): true
  for Ganesh only (C14).
- A destination read helps only at the same pixel, so a backdrop blur
  must end the pass (AN:491-495).
- The "synthesis" leads (AN:653-662): app-drawn corners as a third
  choice, SurfaceFlinger adding fixed properties, a closed effect set
  enabling precompilation, out-of-process rendering as the nearest thing
  to a vector scene graph.

**chrome**
- A pass's pixels are stored unfiltered, so a filter change need not make
  them stale (CH:68-70).
- A static blur is usually rastered into tiles (CH:254-255).
- Quad edges and rounded clips are anti-aliased in the shader because
  passes are single-sample (CH:563-566).
- Partial redraw matters more on a tiler (CH:573-576).
- The 400 x 300 example of damage (CH:597-599) is an illustration.
- The per-quad vocabulary is "the small set of node properties"
  (CH:702-704).

**fuchsia-ca-css**
- Flatland2 is modelled on the hardware composer's layer (FC:74-75).
- Shadow volumes were used in Gfx demos (FC:204-205, memory).
- On macOS a blur radius animates in the render server (FC:252).
- Memory items: `CAGradientLayer` types (FC:230), the public iOS blur API
  (FC:232-233), the talk's year (FC:253-254), the status of Filter
  Effects 1 (FC:301), `shouldRasterize` invalidation (FC:421-422),
  Apple's advice on it (FC:425-426).

**vello**
- No parameter is cheaper to animate than another (VE:198-203).
- The local-against-neighbourhood split is "clean evidence" for Part 4
  (VE:265-270).
- The order in which Blitz asked for filters is a usage signal
  (VE:274-277).

---

## F. Early shape of Part 4

**Answered well by the notes already**
- *How an effect widens damage, and when damage depends on content
  beneath.* Chrome's rule for pixel-moving filters (CH §8), Flutter's
  readback region (FF:173-177), Skia's backward bounds (SL:31, :59),
  SurfaceFlinger's stated outset for each property (AN:225-227).
- *Whether a subtree must become pixels.* Vello's three renderers
  (VE §2), Skia's lazy filter results (SL §2), the conditions under
  which Chrome and Flutter avoid a surface (CH §3, FF §5).
- *Where an effect can live.* Flutter's platform-view mutator list
  (FF:191-196), SurfaceFlinger's fixed properties and single shader hook
  (AN §3), Chrome's per-quad set (CH:337-342), Flatland2's layer
  properties (FC §1.2).
- *Which exemplars chose which API shape*, and the hole punch in three
  systems (AN:403-413, CH:406-411, FC:65-68).
- *Impeller's trade*: the tail against the average, and what was given
  up, subject to section D.

**Not answerable yet**
- *Whether retained coverage stays valid under each effect.* No exemplar
  retains path coverage as Spinext does, except glyphs. The nearest
  precedents are Vello's removed recordings (reasons unread, assignment
  3), Skia's matrix-keyed mask caches (SP:323, :343) and the
  tessellation caches Impeller refused (ID:372-373).
- *What anything costs on a Vulkan tile-based GPU* (assignment 2), and
  whether Impeller's design costs GPU time there (5a).
- *How often each effect is used* beyond stylesheet counts (assignment
  1).
- *Whether knowing the path geometry lets less be materialized.* The
  evidence is for rounded rects, circles and convex paths only (SP:160-165,
  ID:125-128, VE:60, AN:363-364) and for shadows from geometry (SL §4,
  FC:266-268). Nothing in the notes materializes a blur tile by tile.
- *How effects meet 2.5D lighting.* Thin: Skia's shadow model and its
  lighting filters and emboss (SL §4, SP:145-149), one light a window in
  Android (AN:172-179), Gfx's dropped techniques (FC:199-203).

**Hypotheses for the synthesis to test, not conclusions**

H1. *Compositors that ship on phones converge on a closed set of node
properties with analytic fast paths, plus one escape hatch, and they
retain inputs rather than effect outputs.*
For: SurfaceFlinger adds border, box shadow and one shader a layer, each
with its own bounds rule (AN:218-227); Chrome's per-quad set with
everything else a render pass (CH:337-342); Flatland2 (FC §1.2); Core
Animation's property list (FC §2.1); RenderEngine can precompile because
its set is closed while HWUI cannot (AN:509-534); Graphite needs effects
declared in advance (SP:410-440); filtered output is cached across frames
almost nowhere (SL:170, CH:292, ID:348, VE:195, AN:575).
Against: HWUI, Flutter and CSS expose near-general graphs to
applications and survive; Flutter on Skia did cache filtered output after
three stable frames (FF:233-238); SurfaceFlinger now reuses a stale blur
(AN:352-356); Vello is building a general layer-and-filter model; the
"closed set" systems are image compositors, and the charter's question is
about a vector one.

H2. *The useful line is local against neighbourhood, not layer against
no layer.*
For: Vello's classic renderer folds opacity, blend, clip and luminance
mask into its fine pass and cannot do blur at all (VE:77-95); Chrome
splits every downstream rule on "pixel-moving" (CH:71-76); Skia folds
alpha and colour filters into the restore (SL:38).
Against: the mask blur of a rounded rect is neighbourhood in definition
and analytic in practice (SP:160-165); group opacity is local yet still
needs a group unless children do not overlap (FF:148-155, CH:128-132);
a destination read is local and still costly without fetch (ID:153).

H3. *Dropping cross-frame retention buys a better tail and costs the
average where content is static under an animated property.*
For: IS:158-186 with IS:354; ID:372-373. Against: the causal link is an
inference (section E); the comparison stops in 2024; it is raster-thread
time on two phones; the Skia in the comparison is Ganesh, not Graphite.

H4. *On tile-based GPUs the exemplars disagree about MSAA, so "what an
extra pass costs" cannot be taken from any one of them* (C20). To test
with assignment 2.

Outside the charter, flagged only: WebRender (picture caching, a render
task graph, native compositor layers) is the one widely used vector-aware
compositor the charter does not name.
