# Follow-up 1: how often each effect is used

Round 2 notes for Assignment 1 of `gap-pass.md`. Gathered 2026-12-22.

No source found measures effects per frame, pixels covered, or share of
native apps. What follows is proxies, one ecosystem at a time. Do not add
or average them across tables: each counts a different thing.

How pages were read: "raw" means the page or file text was fetched and
searched directly. Nothing below rests on a summarizing fetch; three web
searches were used only to find pages, and one of their claims was wrong
(see Contradictions). `ANDROID17/<path>` below means
`https://android.googlesource.com/platform/<repo>/+/refs/heads/android17-release/<path>`,
read raw; line numbers are not given for those files because the HTML view
was converted to text.

## Summary by effect class

Strength of evidence that the class is common: strong (rendered or
default-on in more than one ecosystem), some, weak (declared only, or an
option), none.

| Effect class | Chrome pipelines | CSS declarations | Android compositor | Flutter / Compose widgets | Reading |
|---|---|---|---|---|---|
| Solid, image, rounded rect | on all 9 sites | border-radius 86% | the bulk of labels | everywhere | strong |
| Rounded or shaped clip | analytic clip on all 9 | clip-path 49% | 50 of 249 labels | default-on in both | strong |
| Rect and rounded-rect blurred shadow | on all 9 | box-shadow 82% | two shadow forms, among the most-hit labels | default-on, elevation | strong |
| Opacity | texture draws with paint alpha on 5 of 9 | opacity 87% | 76 of 249 labels | most common layer property; mostly in transitions | strong |
| Linear gradient | up to 6 of 9 | 76% (2022) | none | almost none | strong on the web only |
| Backdrop blur | cannot be told apart from other blur (up to 4 of 9) | 40% | blur mix up to 16 hits | default-on in Cupertino bars; none in Material | some; strong on iOS-style and Android system UI |
| Foreground blur | same 4 of 9 | about 24% of pages name `blur()` (2022) | none seen | page or menu transitions, options | some |
| Colour matrix | up to 2 of 9 | see CSS filters | 57 of 249 labels | none | strong on Android's compositor (dimming, colour), weak elsewhere |
| Masks (DstIn) | up to 5 of 9 | masks 43% | none | none | some, web only |
| Non-separable or separable blend modes | Multiply on 1 of 9 | about 12% / 4% | none beyond an additive shader mix | isolated uses | weak |
| Morphology, displacement, lighting, convolution, noise, conic gradient, path effects | none | conic 0%; filter `url()` about 7% of pages (2022) | none | one shader (ink sparkle), one (stretch) | none to weak |

The readings are this file's inference; the numbers under them are
sourced below.

## 1. Chrome: pipelines observed on real sites

Source: `SKIA/tests/graphite/precompile/ChromePrecompileTest.cpp:202`
(`kCases`, 255 labels).

**What it counts.** Distinct Graphite pipelines (render pass format x
geometry step x paint) seen when all pipelines were collected from 9 of
the 14 most visited sites (comment at 198-200). The number on each label
is described as uses in those 9 sites
(`PrecompileTestUtils.h:64`). Its maximum is 9 and 34 labels have 9, so
it is read here as the number of sites on which the pipeline appeared
(inference). The labels were made on Dawn over Metal (the comment above
`is_dawn_metal_context_type`, near line 1022), copyright year 2024; the
collection date is not stated.

**What it cannot show.** Draws a frame, area, or which CSS property was
the cause. A class with many variants (formats, gradient stop counts,
clip or not) gets many labels without being used more, so the last two
columns matter more than the first.

"Most sites" is the highest site count of any single label of the class.
It is a lower bound for the class: two labels seen on different sites are
not joined. Rows overlap.

| Class | Labels (of 255) | Most sites (of 9) | Labels on 5+ sites |
|---|---|---|---|
| Solid colour paint | 56 | 9 | 24 |
| Image or video texture | 109 | 9 | 23 |
| of which video (YUV) | 27 | 6 | 6 |
| Linear gradient | 34 | 6 | 3 |
| Radial gradient | 12 | 1 | 0 |
| Conic or sweep gradient | 0 | - | - |
| Dither (always with gradients here) | 43 | 6 | 1 |
| Glyph mask text | 12 | 9 | 5 |
| Colour-atlas text step (`BitmapText[Color]`) | 7 | 3 | 0 |
| Distance-field text | 0 | - | - |
| Analytic rounded rect | 39 | 9 | 4 |
| Path fill, tessellated or fanned, with its cover step | 47 | 9 | 12 |
| Path fill or clip through a coverage mask | 5 | 3 | 0 |
| Stroke | 6 | 9 | 1 |
| Analytic clip (a clip evaluated in the fragment shader) | 72 | 9 | 13 |
| Analytic blurred shape (`AnalyticBlur`) | 5 | 9 | 3 |
| Separable Gaussian pass into a coverage target (R8) | 4 | 4 | 0 |
| Separable Gaussian pass into a colour target | 6 | 4 | 0 |
| Texture drawn with paint alpha | 22 | 5 | 1 |
| DstIn blend (masking) | 5 | 5 | 1 |
| Luma colour filter (luminance masks) | 2 | 4 | 0 |
| Matrix colour filter | 8 | 2 | 0 |
| Multiply blend | 2 | 1 | 0 |
| Any other non-Porter-Duff blend | 0 | - | - |
| Colour space conversion in the shader | 82 | 9 | 9 |
| Multisampled target | 170 | 9 | 36 |
| Morphology, displacement, lighting, convolution, noise, table filter | 0 | - | - |
| Destination read in the label | 0 | - | - |

- Final blend over all labels: SrcOver 203, Src 28, DstIn 5, Clear 2,
  Multiply 2, and 15 depth/stencil-only.
- The blurred shape is the only effect beyond plain fills, text and clips
  seen on every site (label at line 306). It always carries a solid
  colour and a colour-blend filter, the way Blink draws box shadows
  (memory). A shadow whose shape has no closed form goes instead through
  the R8 Gaussian passes: 4 of 9 sites.
- The colour-target Gaussian passes are what `filter: blur()`,
  `drop-shadow()` and `backdrop-filter: blur()` would all produce; the
  label cannot tell them apart.
- Limit: the labels list what Skia was asked to raster and composite in
  the GPU process. Compositor-level opacity therefore shows only as
  "texture drawn with paint alpha", which other causes share.

**What was thought worth precompiling.** Chromium's shipping list has 38
settings (`gpu/command_buffer/service/graphite_precompile.cc`, main,
https://raw.githubusercontent.com/chromium/chromium/main/gpu/command_buffer/service/graphite_precompile.cc,
raw, 2026-12-22): solids, text, images, YUV, small and medium linear
gradients, DstIn, matrix filter, blend colour filter. It has no blur, no
analytic clip, no radial gradient and no Multiply. This is not evidence of
rarity: the test's `skip()` says the blurs are left out because the blur
code is due for revision, the analytic blur because it is internal, and
clips because they need more thought
(`ChromePrecompileTest.cpp:1002-1021`).

## 2. The web: stylesheet declarations

### 2a. Chrome page loads

**What it counts.** Share of Chrome page loads in which the property was
counted at least once by Blink's use counter. A rule that matches no
element counts; so does a library stylesheet that is never used on the
page (per `chrome.md` §9: stylesheet use, not rendering).

| Class | Feature | Share of page loads |
|---|---|---|
| Opacity | opacity | 86.6 (a) |
| Rounded corners | border-radius | 85.9 (a) |
| Transform | transform | 85.1 (a) |
| Shadow, box | box-shadow | 81.9 (a) |
| Shadow, text | text-shadow | 45.4 (a) |
| Foreground filter | filter | 56.9 (a) |
| Backdrop filter | backdrop-filter | 40.4 (a), ~40.477 (b) |
| Clip shape | clip-path | 48.6 (a), ~48.654 (b) |
| Mask | mask-image, mask | 33.1, 25.7 (a); masks as one feature ~43.346 (b) |
| Blend, element | mix-blend-mode | 12.4 (a) |
| Blend, background layers | background-blend-mode | 4.4 (a) |
| Isolation | isolation | 27.8 (a) |
| Layer hint | will-change | 43.3 (a), ~43.301 (b) |
| Background clip (includes text-shaped clip) | background-clip | ~65.435 (b) |
| Border image | border-image | ~6.976 (b) |
| Text paint order | paint-order | ~3.292 (b) |
| Snapshot transitions | view transitions | ~1.402 (b) |

- (a) `chrome.md` §9, dated there 2026-12-20, from chromestatus. Not
  re-read here: chromestatus's robots.txt disallows `/data/`
  (https://chromestatus.com/robots.txt, read 2026-12-22), which is the
  path that note cites. The synthesis should cite (b) where it can.
- (b) Web Platform Features Explorer, which republishes the Chrome
  figure on each feature page; raw, 2026-12-22, no date on the page:
  `https://web-platform-dx.github.io/web-features-explorer/features/<id>/`
  with ids `backdrop-filter`, `clip-path`, `masks`, `will-change`,
  `background-clip-text`, `border-image`, `paint-order`,
  `view-transitions`. It agrees with (a) on all three shared rows. Its
  pages for filter, box-shadow, text-shadow, mix-blend-mode,
  background-blend-mode, isolation, opacity, border-radius, gradients and
  corner-shape carry no figure.

### 2b. HTTP Archive

The latest Web Almanac with a CSS chapter is 2022. The 2024 and 2025
tables of contents list none
(https://almanac.httparchive.org/en/2024/table-of-contents,
https://almanac.httparchive.org/en/2025/table-of-contents, raw).

**What it counts.** Pages in the July 2022 crawl (10,328,202 mobile,
7,303,959 desktop) whose CSS declares the value. Home pages mostly;
declared, not rendered.

Chapter: https://almanac.httparchive.org/en/2022/css (raw). Counts: its
linked results sheet, tabs for figures 1.32 and 1.51 to 1.54 (raw CSV,
https://docs.google.com/spreadsheets/d/1OU8ahxC5oYU8VRryQs9BzHToaXcOntVlh6KUHjm15G4/).

| Class | Value | Pages, mobile | Share of all mobile pages | As published |
|---|---|---|---|---|
| Linear gradient | linear-gradient | 7,870,019 | 76% | same |
| Radial gradient | radial-gradient | 1,534,448 | 15% | same |
| Repeating linear | repeating-linear-gradient | 388,145 | 4% | same |
| Conic | conic-gradient | - | 0% (rounded) | same |
| Foreground blur | filter: blur() | 2,498,337 | 24% (derived) | 31% of pages that set `filter` |
| Drop shadow filter | drop-shadow() | 1,821,572 | 18% (derived) | 22% |
| Colour filters | grayscale() | 1,805,783 | 17% (derived) | 22% |
| | brightness() | 1,626,017 | 16% (derived) | 20% |
| | saturate() | 869,557 | 8% (derived) | 11% |
| | contrast(), sepia() | 670,639; 671,255 | 6% each (derived) | 8% each |
| SVG filter graph | filter: url() | 673,340 | 7% (derived) | 8% |
| Clip shape | clip-path, any | 3,389,223 | 33% (derived) | - |
| | inset() | 2,977,199 | 29% (derived) | 88% of pages that set it |
| | polygon() | 572,178 | 6% (derived) | 17% |
| | circle(); url(); ellipse() | 238,421; 87,625; 62,183 | 2%; 1%; 1% (derived) | 7%; 3%; 2% |
| Blend, any | either blend property | 1,918,501 | 19% | same |
| | multiply | 805,503 | 8% (derived) | 42% of pages with a blend mode |
| | overlay; screen | 638,764; 626,891 | 6%; 6% (derived) | 33%; 33% |
| | hue; saturation; luminosity | - | about 1% each (derived) | 4%; 4%; 6% |

- "Derived" is the page count, or the published share, over all mobile
  pages. The query's base for filter shares is pages that set `filter`
  (8,121,041 mobile), most of them only for old Internet Explorer values
  (`alpha()` alone is on 68% of that base), so the published 31% for blur
  reads high or low depending on the base chosen.
- The query takes only the first function of a filter list
  (`effects_filter_functions.sql`,
  https://raw.githubusercontent.com/HTTPArchive/almanac.httparchive.org/main/sql/2022/css/effects_filter_functions.sql),
  so functions usually written second are undercounted. It covers
  `filter` only. **No breakdown of `backdrop-filter` by function was
  found anywhere.**
- `inset()` dominating `clip-path` fits the screen-reader hiding idiom
  (memory), which draws nothing. Shaped clips are the 6% polygon and the
  smaller rows.
- Animated properties (2022, share of pages naming the property in a
  transition): all 53%, opacity 50%, transform 38%, background-color 20%,
  box-shadow 13%. Filter is not in the chapter's list; the 2020 chapter
  had it at 7% (https://almanac.httparchive.org/en/2020/css, raw).
- 2020 chapter: backdrop-filter on 6% of pages, clip-path on 19%,
  mix-blend-mode on 13%, valid CSS filters on 22%. More than 75% of
  gradients had two colour stops.
- 2021 chapter (https://almanac.httparchive.org/en/2021/css, raw): two
  stops at the median, four at the 90th percentile.

### 2c. Project Wallace, 2026

**What it counts.** Distinct values a site declares, over about 100,000
sites (https://www.projectwallace.com/the-css-selection/2026, raw).

| Percentile of sites | p10 | p25 | p50 | p75 | p90 |
|---|---|---|---|---|---|
| Unique box shadows | 1 | 5 | 17 | 34 | 60 |
| Unique text shadows | 0 | 0 | 1 | 3 | 7 |

It has nothing on filter, backdrop-filter, blend modes, masks or gradients.

## 3. Android's compositor: RenderEngine pipelines

Source: `SKIA/tests/graphite/precompile/AndroidPrecompileTest.cpp`. Two
lists, both from Android on Vulkan (comment at 1834):

- Old list (`kOldLabels`, line 45): all pipelines from the main Android
  user journeys, "including various HDR cases" (37-38). Dated additions
  run to 2025-06-17. 307 entries (306 distinct) after leaving out 20
  marked synthetic or fake and one disabled block. No hit counts.
- New list (`kNewLabels`, line 830), dated 2025-10-08: 249 entries after
  leaving out 2 synthetic ones. Each has a number, 1 to 72. The file does
  not say what it is; the only definition (Chrome's, above) cannot apply.
  Read it as "more is more common" and nothing finer.
- 73 labels are in both.

**What it counts.** Pipelines used by SurfaceFlinger's RenderEngine when
it composites windows on the GPU. Layers that the hardware composer takes
never appear here, and neither does what apps draw with HWUI. HDR cases
were exercised on purpose, so tone-mapping rows are over-represented.

| Class | Old (of 307) | New (of 249) | New: highest number | New: sum |
|---|---|---|---|---|
| Image source (a window or video) | 269 | 229 | 72 | 972 |
| of which external video format | 33 | 27 | 39 | 169 |
| Rounded rect as the geometry | 101 | 67 | 72 | 340 |
| Analytic clip in the shader | 70 | 50 | 24 | 149 |
| both together | 16 | 5 | 3 | 8 |
| Layer alpha on an image or shader | 89 | 76 | 65 | 317 |
| Matrix colour filter | 82 | 57 | 38 | 162 |
| Dither | 57 | 39 | 26 | 95 |
| Colour conversion or tone mapping (`LinearEffect`) | 141 | 102 | 24 | 291 |
| Local tone mapping (`MouriMap`) | 23 | 18 | 18 | 77 |
| Gain map | 3 | 2 | 7 | 9 |
| Edge extension (stretching an animating window's border) | 23 | 31 | 5 | 65 |
| Box shadow shader (`BoxShadowEffect`) | 1 | 6 | 29 | 54 |
| Elevation shadow (vertices with the Gaussian colour filter) | 4 | 2 | 26 | 27 |
| Backdrop blur, final mix (`BlurFilter_Mix`) | 6 | 5 | 16 | 24 |
| Backdrop blur, Kawase passes | 6 (3 obsolete) | 0 | - | - |
| Skia analytic or rounded-rect blur | 1 | 0 | - | - |
| Additive mix with a solid colour | 7 | 11 | 10 | 23 |
| Any gradient, text, stroke, non-SrcOver/Src blend | 0 | 0 | - | - |
| Path (non-rrect) coverage | 9 | 1 | 31 | 31 |

- Rounded corners are near-universal in GPU composition: the two
  highest-numbered labels are a rounded rect with a window's image,
  without and with alpha (831-838).
- The two shadow forms are the 9th and 11th labels by order (864-875).
- The blur mix, which is what draws a blur region or background blur into
  the scene, is at 904-907 (number 16), with four lower variants.
  The new list has no blur down- or up-sample pass, so either the capture
  or the blur algorithm differed; the file does not say.
- Android 17's shipping precompile code warns that precompilation is not
  yet supported for any of its blur algorithms, and has two cases for
  elevation drop shadows
  (`ANDROID17/libs/renderengine/skia/compat/GraphitePipelineManager.cpp`,
  repo `frameworks/native`, `chooseBlurPrecompileSettings` and
  `kDropShadows`). It disables external-format video cases with
  `RE_ENABLE_EXTERNAL_FORMAT_PRECOMPILES 0`.
- The older path primes its shader cache by drawing, among others,
  elevation shadows, box shadows, blur, rounded-corner clips, picture-in-
  picture, hole punch, dimmed layers and edge extension
  (`ANDROID17/libs/renderengine/skia/Cache.cpp`, the `draw*Layers`
  functions; repo `frameworks/native`). This is a list of what its
  authors expect to be common, not a measurement.

## 4. Compose Material 3

**What it counts.** Call sites in the library's shared source, not
screens or apps. 132 files read of
`compose/material3/material3/src/commonMain/kotlin/androidx/compose/material3`
(with `carousel`, `internal`, `pulltorefresh`, `style`; tokens apart),
androidx-main at 2026-12-22, raw from
https://raw.githubusercontent.com/androidx/androidx/androidx-main/ .
Code comments are left out where the count is by call.

| Effect | Call sites | On by default? |
|---|---|---|
| `graphicsLayer` blocks | 34 | see below |
| alpha in one | 17 | mostly animated: labels, chip icons, snackbar, menu, tooltip, search |
| scale in one | 14 | animated: sheets, drawers, menus, tooltip, rail (predictive back, entry) |
| shape or clip in one | 10 | yes |
| shadow in one | 6, two of them in `Surface.kt`, which nearly every container uses | see below |
| Shape clip (`Modifier.clip`) | 13 | yes |
| Rect clip | 12 | text fields, tab rows, progress, app bars |
| Compositing strategy set | 1 (`NavigationItem.kt`, modulate alpha, which avoids a layer) | yes |
| Tint colour filter | 2 files (icons) | yes |
| Blend mode other than SrcOver | 1 file (`TimePicker.kt`: Clear, Xor, DstOver for the dial's selector) | in the time picker |
| Gradient | 1 (`TimePicker.kt`) | in the time picker |
| Blur, RenderEffect, backdrop, runtime shader | **0** | - |
| `dropShadow`, `innerShadow`, `Modifier.shadow` | 0 | - |
| Path effect (dash) | 0 | - |

- Default resting elevation shadow above zero (component defaults and
  `tokens/*.kt`; levels are 1, 3 and 6 dp for 1 to 3): elevated card and
  button and chips (1), menu and rich tooltip (3), scaffold bottom sheet
  (1), floating toolbar with a button (1), floating action button and
  snackbar (6).
- Default zero: `Surface`, filled and outlined cards, filled buttons,
  flat chips, modal bottom sheet, search bar. Several tokens with a
  non-zero elevation (dialog, date picker, navigation bar) feed a tonal
  colour or nothing: the matching default is 0 dp, for example
  `AlertDialog.kt:219`, `SearchBar.kt:2050`, `AppBar.kt:2320`.

## 5. Android SystemUI

Read, not tallied: the tree has no index that could be searched without
signing in, so only named files were read. All `ANDROID17`, repo
`frameworks/base`.

| Surface | Mechanism | Condition |
|---|---|---|
| Notification shade, quick settings, wake and unlock, app launch | whole-window background blur, animated radius (`NotificationShadeDepthController.kt`, `BlurUtils.applyBlur`) | device supports cross-window blur and it is enabled; dimensions 1 px to 23 px, or 34 dp under the `notification_shade_blur` flag |
| Bouncer | same path | `bouncerUiRevamp` flag |
| Power menu | blur behind the window, 34 dp (`GlobalActionsDialogLite.java`) | `blur_on_more_surfaces` flag, translucent menu, and the device setting `config_enableBlurExpansion` (default true in `core/res/res/values/config.xml`) |
| Volume dialog, lock screen shortcuts, fingerprint icon, notification backgrounds, bottom sheets, dreams | blur radius dimensions exist (15 to 50 dp, `packages/SystemUI/res/values/dimens.xml`) | flags `blur_on_more_surfaces`, `enable_lockscreen_blur`, `lockscreen_blur_for_notifications`; code not traced |

- The number of blurred surfaces is growing: `systemui.aconfig` in
  Android 17 describes `blur_on_more_surfaces` as adding volume and power,
  and `enable_lockscreen_blur` as adding lock screen surfaces.
- Whether those flags are on in the shipped release is not in the source
  (their values live elsewhere).
- Blur is dropped at run time by a user setting, battery saver or a
  critical thermal state (comment in `WindowRootViewBlurInteractor.kt`).

## 6. Flutter's built-in widgets

**What it counts.** Lines that construct the effect in non-comment source
of `FLUTTER/packages/flutter/lib/src/{material,cupertino,widgets}`
(182, 52 and 186 files). It says what the framework's own widgets do, not
what apps add. Cells are "lines / files". The `widgets` column includes
the wrappers' own definitions, so read it as a list of who uses what.
Counts are lower than the gap pass's quick look because
`Opacity(` there also matched `withOpacity(` and similar names.

| Effect | material | cupertino | widgets | On by default |
|---|---|---|---|---|
| Fixed or driven `Opacity` | 7 / 5 | 6 / 5 | 2 / 1 | partly; mostly transitions, scroll fades, disabled state |
| `FadeTransition`, `AnimatedOpacity` | 42 / 17 | 27 / 6 | 12 / 8 | in transitions |
| Transform and its transitions | 70 / 28 | 29 / 10 | 181 / 37 | yes |
| `BackdropFilter` | 1 / 1 | 5 / 4 | 3 / 2 | Cupertino yes, others no (below) |
| `ImageFiltered` | 0 | 0 | 2 / 2 | stretch overscroll only |
| `ColorFiltered`, `ShaderMask` | 0 | 0 | wrappers only | no |
| `ClipRRect`, `ClipRSuperellipse` | 5 / 4 | 10 / 4 | 3 / 2 | yes |
| `ClipRect` | 12 / 8 | 6 / 2 | 15 / 13 | yes |
| `ClipPath` | 2 / 2 | 1 / 1 | 6 / 3 | rare |
| `saveLayer` | 2 / 1 (disabled chip) | 0 | 3 / 1 (inspector) | no |
| Physical model (elevation) | 3 / 2 (`Material`, bottom app bar) | 0 | 3 / 2 | yes |
| `drawShadow` direct | 3 / 3 (sliders, mergeable) | 0 | 3 / 1 (inspector) | slider thumbs |
| `BoxShadow` | 12 / 2 (the elevation table, switch) | 11 / 5 | 1 / 1 | small controls, menus |
| Mask blur | 0 | 1 / 1 (menu shadow) | 0 | yes, that menu |
| Gradient | 0 | 4 / 2 (checkbox, radio) | 0 | yes, there |
| Blend mode set | 1 / 1 (chip) | 5 / 1 (menu: overlay, plus, hardLight) | parameters | in those |
| Fragment shader | 4 / 1 (`ink_sparkle`) | 0 | 5 / 1 (`stretch_effect`) | see below |

- Backdrop blur, default on: the Cupertino navigation bar, enabled when
  its background is not opaque and the option is left true
  (`FLUTTER/packages/flutter/lib/src/cupertino/nav_bar.dart:253-255,
  378`); the tab bar when not opaque (`bottom_tab_bar.dart:198-201`); the
  default bar colour has alpha 0xF0 (`theme.dart:27-28`); dialogs, action
  sheets and the menu through one popup surface (`dialog.dart:535, 727,
  1313`; `menu_anchor.dart:1101`); the desktop text toolbar
  (`desktop_text_selection_toolbar.dart:109`); the context menu's
  barrier (`context_menu.dart:476`).
- Backdrop blur, option only: Material's stretchy app bar with
  `StretchMode.blurBackground` (`flexible_space_bar.dart:277-284`;
  the default list, line 90, has only the zoom), and a route's
  barrier filter (`widgets/routes.dart:2276`).
- So Material uses no blur by default, in Flutter as in Compose.
- Elevation above zero in the Material 3 defaults does not mean a
  shadow. Transparent shadow colour by default: dialog, date picker,
  bottom sheet, drawer, navigation bar, navigation drawer, bottom app bar
  (`dialog.dart:1965`, `date_picker_theme.dart:1256`,
  `bottom_sheet.dart:1482`, `drawer.dart:780`, `navigation_bar.dart:1429`,
  `navigation_drawer.dart:727`, `bottom_app_bar.dart:317`). A real one:
  card (1), elevated button and chips (1), popup menu (3), search bar
  (6), and, where the class leaves the colour to the theme, floating
  button (6), menu (3) and snack bar (6) (`card.dart:303`,
  `popup_menu.dart:1839`, `search_anchor.dart:1856`,
  `floating_action_button.dart:777`, `menu_anchor.dart:4228`,
  `snack_bar.dart:943`).
- The sparkle shader is the default ink effect of Material 3 on Android
  (not the web) only (`material/theme_data.dart:417-422`); it runs during
  a press.

## Retention

Nothing new on caches. One point bears on the question: opacity and
transform are what built-in widgets and the web animate most (sections 2b,
4, 6). Blur radius is animated in Android's shade
(`NotificationShadeDepthController.kt`), in Flutter's stretchy app bar
(option) and in the Cupertino menu's shadow (`menu_anchor.dart:1196`,
radius follows the open animation), so blur-radius animation is real but
confined to transitions.

## Looked for and not found

- Any measurement of effects a frame, area covered, or render surfaces on
  real pages or apps.
- Any published study of how many Android or iOS apps use blur, shadows,
  `saveLayer`, `RenderEffect` or `graphicsLayer`. Two searches; nothing.
- `backdrop-filter` by function; gradients in Chrome's counters; a CSS
  chapter later than 2022.
- A Chrome counter of rendered, not declared, visual effects. Blink's
  feature list has "Rendered" counters for form-control appearance only;
  for filters it has one counter a function (`kCSSFilterBlur` and so on),
  whose values were not read (robots.txt).
  Source: https://raw.githubusercontent.com/chromium/chromium/main/third_party/blink/public/mojom/use_counter/metrics/web_feature.mojom
- What the numbers on Android's new label list count.
- Release values of the SystemUI blur flags.
- A complete tally over SystemUI, or anything on what Android apps (as
  against the compositor) draw through HWUI.
- An equivalent for iOS or macOS; no public pipeline list or counters.

## Contradictions between sources

- `filter: blur()`: the 2020 Almanac says 4% of pages; the 2022 sheet
  gives 24% of mobile pages. The 2020 text counts only filters that Blink
  recognizes, the 2022 query any declaration, and two years passed; the
  split between method and growth is unknown.
- `clip-path` in 2022: 33% of pages, of which nearly nine in ten use
  `inset()`; Chrome's 49% in 2026 therefore overstates shaped clipping by
  a wide margin if the mix held.
- `backdrop-filter`: 6% (2020, HTTP Archive pages) against 40% (2026,
  Chrome page loads). Different populations; both count declarations.
  A search result offered a third figure, 3.7%, from a W3C comment of
  December 2025. That is wrong: the comment cites Chrome property 805,
  which is `text-wrap-mode`
  (https://lists.w3.org/Archives/Public/public-css-archive/2025Dec/0424.html;
  id in Chromium's `css_property_id.mojom:872`).
- Declared against observed: backdrop and foreground blur are named on
  40% and 57% of page loads, while colour-target blur passes appeared on
  at most 4 of 9 top sites for any one label. The two are compatible, but
  the 9 sites are too few and too large to scale from.
- `mix-blend-mode` is on 12% of page loads, and yet Multiply, on one site
  of 9, is the only such blend observed.
- Material 3 elevation: the design tokens give dialogs and date pickers 6
  dp, but neither toolkit draws a shadow for them by default (sections 4,
  6). A count of elevation tokens would overstate shadows.

## Leads

- The Chrome counters could be read by a person at
  https://chromestatus.com/metrics/css/popularity; a script may not.
- HTTP Archive's BigQuery tables hold parsed CSS and would answer
  `backdrop-filter` by function; that needs an account.
- For Part 4: across every table the frequent set is small and the same:
  rounded rect or rounded clip, opacity, transform, box-shaped blurred
  shadow, and, in system UI and iOS-style chrome, backdrop blur; plus a
  colour matrix in the Android compositor. Blend modes, masks, SVG filter
  graphs and custom shaders are rare in everything that looks at
  rendering or at shipped widgets, though stylesheets name some of them
  often (inference from the tables).
