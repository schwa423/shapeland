# Notes: follow-up 4, holes in the taxonomy

Gatherer area: Assignment 4 of `gap-pass.md`: text in Skia (4a),
`box-shadow`, `text-shadow` and Chrome's own shadows (4b), Skia's
anti-aliasing modes (4c), image mips and Chrome's image cache (4d).

Sources, all read as raw source; nothing was built or run:

- Skia checkout at `SKIA`, HEAD 152a825 (2026-12-22), shallow. A bare
  file name with a line is a file named in full nearby.
- Chromium files as `chromium/src/<path>`, raw from
  chromium.googlesource.com at HEAD ca5e9802, fetched 2026-12-22. Its
  robots.txt allows file pages and disallows logs, blame and archives, so
  there is no history here.

"(inference)" marks a conclusion drawn from the cited code. Sub-run basics
are also in `research/app-ui-framework-text.md`.

## 1. Text in Skia (4a)

### The text row of Part 1

| Property | Value |
|---|---|
| Computes | coverage per glyph (A8, LCD per channel, or distance field), or premultiplied colour (ARGB glyphs), then the ordinary paint pipeline |
| Inputs | glyph run, font, matrix, paint; mask filter, path effect and stroke are baked into the glyph; shader and blend are not |
| Kind | geometry (coverage) source; colour glyphs are an image source |
| Offscreen | no, except large colour glyphs (one `saveLayer` each) and large glyphs with a mask filter |
| Bounds growth | none for fill; stroke width; blur extent when filtered |
| Reach | local, reading the atlas; the blur neighbourhood is spent on the CPU per glyph |
| Commutes with | integer translation; opacity; clip. Not with scale or rotation (derived: hinting and pixel snapping make the direct mask resolution specific; the distance field commutes approximately within its scale range) |

### Sub-run kinds, in the order they are tried

`SKIA/src/text/gpu/SubRunContainer.cpp:1494-1817`. Each kind takes the
glyphs it can and passes the rest on, so one run can end up in several.
Ganesh and Graphite share this code. Hairline-stroked text and text above
the maximum size skip every atlas kind (1562-1563).

| Kind | Chosen when | What is drawn |
|---|---|---|
| Distance field (1565-1607) | shader derivatives exist, **no mask filter**, fill or wide stroke, size in [min, max], or perspective (`SubRunControl.cpp:76-87`). Min is 162 px unless the surface asks for device-independent fonts, then 18 (37-42). Max is 384 px on Android, 256 on Mac, 324 elsewhere (`SKIA/include/gpu/graphite/ContextOptions.h:89-99`) | A8 field made at 32, 72 or 162 px (also 256 on Mac), each valid for a range of matrix scales (30-35, 103-146) |
| Direct mask (1615-1659) | no perspective, device size under 256 px (`SubRunControl.cpp:59-73`), not an emboss filter. Comments call this the 99.99% case | device-resolution mask, one texel to one pixel |
| Drawable (1662-1685) | colour glyph too large, or in perspective | the glyph's picture replayed inside its own `saveLayer` (643-662) |
| Path (1687-1712) | uncoloured glyph too large, or in perspective | ordinary path draw |
| Transformed mask (1714-1813) | what is left, such as large bitmap colour glyphs | mask of at most 254 px, scaled with bilinear sampling |

So distance fields are the exception at default settings: only 162 px and
up, or perspective.

### Mask filter, stroke, shader and colour on text

- `SkCanvas` skips its usual mask-filter layer for text
  (`SKIA/src/core/SkCanvas.cpp:2565-2572`, slugs 2589-2612). The scaler
  context filters **each glyph on the CPU** and the result is cached as a
  glyph (`SKIA/src/core/SkScalerContext.cpp:298-312, 720-800`). Filter,
  path effect and stroke are part of the strike descriptor (1250-1264,
  1353-1365).
- Consequences (inference): blurred text is a sum of blurred glyphs, not
  the blur of the run, so halos overlap and add up between neighbours;
  and each new sigma is a new strike, with every glyph rasterized, blurred
  and uploaded again.
- A shader on text is applied in the normal paint with the glyph as
  coverage; the atlas is untouched. For ARGB glyphs the paint's shader is
  ignored (`SKIA/src/gpu/graphite/Device.cpp:1571-1581`).
- Large glyphs as paths: with a shader, path effect, stroke or non-blur
  mask filter, each path is transformed and marked volatile, so path
  caches cannot keep it; otherwise it is drawn with the canvas matrix
  (`SubRunContainer.cpp:416-453`).

### Colour glyphs that are effect graphs

- COLRv0, COLRv1 and SVG glyphs report the ARGB mask format and never a
  path (`SKIA/src/ports/SkFontHost_FreeType.cpp:1343, 1381-1382,
  1408-1410`; `SKIA/src/ports/SkTypeface_fontations.cpp:619-621`).
- Below 256 px the graph is run once, on the CPU, into an ARGB mask
  (`SkFontHost_FreeType.cpp:1502-1529`), then lives in the atlas like any
  glyph. The paint's foreground colour is part of the key only for fonts
  that say they need it (`SkScalerContext.cpp:1315-1318`).
- Above, the graph is a retained `SkDrawable` (1560-1591) replayed on each
  draw: the display list is kept, the pixels are not.

### When LCD text is dropped

| Cause | Where |
|---|---|
| Text too big (over 48 px) | `SkScalerContext.cpp:1185-1202, 1271-1273` |
| Pixel geometry unknown | `SkScalerContext.cpp:1278-1281`; distance fields too (`graphite/Device.cpp:2257-2258`) |
| Inside a `saveLayer` without the preserve-LCD flag: the layer's device gets unknown geometry | `SkCanvas.cpp:1092-1094` |
| Blend mode | **not** dropped: Graphite reads the destination for LCD with any blend but SrcOver (`SKIA/src/gpu/graphite/ContextUtils.cpp:52-55`) |
| Non-opaque target | **no test found**: Skia leaves it to the client. Chrome's rules are in `chrome.md` section 6 |

### What each cached form survives

| Sub-run in a cached blob | Reused when | Where in `SubRunContainer.cpp` |
|---|---|---|
| Direct mask | same 2x2 matrix, integer translation | 39-52; `VertexFiller.cpp:78-105` |
| Transformed mask | the kept mask is big enough | 891-895 |
| Distance field | scale stays within the field's range | 1032-1034 |
| Path, drawable | always | 481-483, 726-728 |

- A **slug** is a blob frozen at one matrix, serializable, holding its
  strikes (`SKIA/src/text/gpu/SlugImpl.cpp:83-136`). One with direct masks
  draws only under an integer translation of that matrix; under anything
  else it draws **nothing**, not a fallback (83-97). The option
  `fSupportBilerpFromGlyphAtlas`, off by default
  (`SKIA/include/gpu/graphite/ContextOptions.h:112`), pads glyphs by a
  pixel and lets the slug be resampled.
- Free to animate (derived): integer translation, opacity, shader, and
  colour for A8 text while its luminance bucket is unchanged. Not free:
  fractional translation (new blob, and up to 4 subpixel variants a glyph
  on each unsnapped axis, `SKIA/src/core/SkGlyph.h:52`), scale and rotation
  (a new strike per step), blur sigma, and any colour change of LCD text
  (`TextBlobRedrawCoordinator.cpp:226-232`).

## 2. Shadows in Chrome (4b)

### CSS to Skia

All three use `cc::DrawLooper`: per shadow, one ordinary draw with a
normal-style blur mask filter, a colour filter that substitutes the shadow
colour, and an offset (`chromium/src/cc/paint/draw_looper.cc:22-43`).
Sigma is half the CSS blur radius
(`chromium/src/third_party/blink/renderer/core/style/shadow_data.h:76-82`);
bounds grow by ceil(3 sigma) plus spread, moved by the offset
(`shadow_data.cc:32-43`).

| CSS | Blink code | Skia call |
|---|---|---|
| outer `box-shadow` | `.../core/paint/box_painter_base.cc:282-383`: clip out the border box, outset the shape by the spread, fill | `drawRRect` or `drawRect` with blur; a path if the corners are not an rrect |
| inset `box-shadow` | `box_painter_base.cc:508-574`: clip to the padding box, fill a larger rect with a hole | `drawDRRect` with blur, or a path difference (`.../platform/graphics/graphics_context.cc:865-884`). Plain fill if the hole is empty (546-552) |
| `text-shadow` | `.../core/paint/text_painter.cc:83-104, 147-163` | the glyph run once per shadow with blur, then the text |
| `text-shadow` with underlines etc. | `text_shadow_painter.cc:17-74`, `text_decoration_painter.cc:161, 237` | decorations go through a layer with a drop-shadow image filter |

Outer shadows that are transparent or fully hidden are skipped (248-265).
For out-of-process raster, `text-shadow` becomes one slug per looper layer
(`chromium/src/cc/paint/paint_op.cc:1802-1848`), so section 1 applies:
the blur is per glyph, on the CPU, cached in the glyph atlas.

### Fast path

| Case | Graphite | Ganesh |
|---|---|---|
| Outer, rect or rrect | analytic, one draw, no offscreen (`SKIA/src/core/SkCanvas.cpp:2082-2151`; `SKIA/src/gpu/graphite/Device.cpp:2673-2723`) | analytic for a rect that keeps right angles; for a circle under a similarity; for an rrect only when its corners are equal and circular in device space and it is large enough for a nine-patch (`SKIA/src/gpu/ganesh/GrBlurUtils.cpp:934-950, 1036-1157`) |
| Outer, other shapes | mask-filter layer: offscreen and blur | mask drawn, blurred, cached under the shape's key (1163-1246) |
| Inset | mask-filter layer, every raster (`SkCanvas.cpp:2296-2306`; `SkCanvasPriv.cpp:254-290`) | a volatile even-odd path (`SKIA/src/gpu/ganesh/Device.cpp:651-698`), which has no key (`GrStyledShape.cpp:313, 437, 560`), so the blurred mask is remade every raster |

**Outer shadows are fast; inset shadows have no fast path in either
backend, and no cache** (inference from the two paths above). Unequal or
elliptical corners leave Ganesh's fast path too.

### Retained or composited

- CSS shadows are painted into the element's layer tiles. No shadow cache
  and no compositor property was found in the files read. Moving or fading
  the composited layer is free; any change of offset, blur, spread or
  colour re-rasters the tiles it touches (inference).
- Chrome's **own** UI shadows are the opposite: a composited nine-patch.
  Code: `chromium/src/ui/decoration/`.
  - A key and an ambient shadow from one elevation
    (`chromium/src/ui/gfx/shadow_value.cc:115-129`), drawn once with the
    same looper into an image with a 1 px stretchable centre
    (`decoration_details.h:69-104`, `decoration_util.cc:52-72`).
  - Process-wide cache keyed by corner radii and shadow values; unowned
    entries are dropped on a miss once it holds 16
    (`decoration_details.h:111-180`).
  - Resizing only moves the patches; the image is uploaded again only when
    the appearance changes (`decoration.cc:253-316`).
  - An elevation change **cross-fades two nine-patches** over 100 ms
    instead of animating a blur (`shadow.cc:24, 83-91`;
    `decoration.cc:225-251`).
  - The covered centre is excluded from drawing (`shadow.cc:172-184`).

## 3. Anti-aliasing modes in Skia (4c)

**Ganesh** uses analytic coverage on single-sampled targets, plain MSAA on
multisampled ones, and dynamic MSAA where the surface asks for it
(`SKIA/include/core/SkSurfaceProps.h:58-59`): the target stays
single-sampled, a render pass starts multisampled only if some draw needs
it, paths and stencil always do, and rects and rrects keep analytic
coverage (`SKIA/src/gpu/ganesh/SurfaceDrawContext.cpp:319-321, 603-604,
1822-1823, 1986-1988`; `SurfaceDrawContext.h:623-631`). On Vulkan this
needs a target usable as an input attachment, to load the resolved pixels
back into the MSAA attachment (`SKIA/src/gpu/ganesh/vk/GrVkCaps.cpp:1883-1890`).
**Graphite** picks one path strategy per context
(`SKIA/src/gpu/graphite/RendererProvider.cpp:92-114`): compute (only if
built with Vello's shaders), else a CPU-rasterized coverage atlas if MSAA
is avoided, else tessellation with MSAA, with a small-path atlas if a size
is set (at most 256 paths a device, `Device.cpp:2367-2375`). The strategy
does not affect simple rects, rrects, hairlines, text, edge-AA quads or
blurs, which are always analytic (`RendererProvider.h:35-36`). Both
default to 4 samples (`ContextOptions.h:61`, `GrContextOptions.h:194`);
Chrome asks Ganesh for 8, and switches Graphite to 1 sample, hence the CPU
atlas, on older Intel
(`chromium/src/gpu/command_buffer/service/skia_utils.cc:115-118, 141-151`).

## 4. Image sampling and its retention (4d)

- **Mip generation.** Ganesh on Vulkan: a chain of `vkCmdBlitImage`, each
  level from the last, linear, one barrier a level, outside any render
  pass (`SKIA/src/gpu/ganesh/vk/GrVkGpu.cpp:1504-1590`). Graphite: one
  draw into a scratch surface plus one texture copy per level
  (`SKIA/src/gpu/graphite/TextureUtils.cpp:562-652`), so about two passes a
  level. Neither filters in linear light; Graphite's comment says so
  (576-580).
- **When.** Ganesh keeps a dirty flag and regenerates when a mipped texture
  is next sampled (`GrTextureProxy.h:50-55`, `GrRenderTask.cpp:188`).
  Graphite regenerates the whole chain after **every** render pass into a
  mipped target (`SKIA/src/gpu/graphite/draw/DrawContext.cpp:364-369`).
- **Chrome's cache**, `chromium/src/cc/tiles/gpu_image_decode_cache.cc`:
  the image is decoded and uploaded at the smallest power-of-two level that
  is not smaller than drawn (1556-1579; `mipmap_util.cc:36-68`), not at the
  exact size, so that entries are reused. GPU mips are added only for
  medium quality and shrinking draws (127-152), later if first needed later
  (2100-2105), by copying into a mipped texture
  (`chromium/src/cc/paint/image_transfer_cache_entry.cc:725-796`).
- So shrinking reuses the entry; growing past the uploaded level discards
  it and decodes and uploads again (2535-2580).

## Retention

| Item | Kept | Keyed by | Invalidated by |
|---|---|---|---|
| CPU strike | glyph metrics, masks, paths, drawables | typeface, size, 2x2 matrix, stroke, luminance, gamma, format, foreground colour if used, path effect, mask filter (`SKIA/src/core/SkScalerContext.h:70-144`) | LRU, 2 MiB or 2048 strikes (`SkStrikeCache.h:32-37`) |
| GPU strike | where each glyph sits in the atlas | strike, then glyph ID with subpixel position, format, padding, distance-field bit (`SKIA/src/text/gpu/PackedGPUGlyphID.h:20-89`) | LRU (`StrikeCache.cpp:43-95`) |
| Glyph atlas, one each for A8, 565, ARGB | pixels in plots of 256 to 512 px; default 8 MiB budget; Chrome 2 MiB on low-end devices (`chromium/src/gpu/config/skia_limits.cc:79-103`) | as GPU strike | least recently used plot, never one the pending flush uses; if none is free the draw is split by a flush (`SKIA/src/gpu/graphite/DrawAtlas.cpp:268-308`); idle pages compacted away (330-470) |
| Atlas coordinates in a sub-run | texture coordinates | atlas generation (`SKIA/src/gpu/graphite/text/GlyphData.cpp:46-124`) | any eviction in that atlas |
| Text blob cache, per context or recorder | sub-runs: positions and glyph lists, no pixels | blob ID, colour luminance, stroke, pixel geometry, blur style and sigma, and for direct masks the 2x2 and fractional translation (`SKIA/src/text/gpu/TextBlob.cpp:84-185`) | death of the client's blob; LRU over 4 MiB (`TextBlobRedrawCoordinator.h:114`); reuse test of section 1. Never cached with a path effect or non-blur mask filter |
| Slug | as a blob, held by the client | the client | a matrix other than integer translation (direct masks) |
| CSS `box-shadow` | nothing of its own; pixels in tiles | tile | repaint |
| Ganesh blurred mask, outer shadow off the fast path | mask texture | shape key and blur | budget LRU |
| CSS `text-shadow` | blurred glyphs | as strike, sigma included | as strike |
| Chrome UI shadow | nine-patch image | corner radii, shadow values | new appearance; 16-entry limit |
| Graphite atlas for small paths; Ganesh paths | see `skia-layers.md` | | |
| Chrome decoded image | texture at one mip level, optional mips | image frame; compatible scale, quality, colour space (342-359, 2535-2580) | growing past the level; unreferenced 30 s (1364-1409); 2000 items (70-74); byte budget |

## Vulkan and mobile tile-based GPUs

| Item | What the source says |
|---|---|
| Dynamic MSAA | Discardable MSAA in tile memory is preferred on ARM Mali, where a comment reports wins of 50 to 60%; the same comment reports many regressions on Adreno (`GrVkCaps.cpp:399-426`). Off for dynamic MSAA on Imagination, for GPU lockups (561-571), and on Qualcomm with Android 9 or older (553-559) |
| Graphite MSAA | Uses `VK_EXT_multisampled_render_to_single_sampled` where present; off on Qualcomm drivers before 512.822 (`SKIA/src/gpu/graphite/vk/VulkanCaps.cpp:786-791`). Intel avoids MSAA (751-754), so all paths go to the CPU atlas |
| Mips | Blits on Ganesh Vulkan; draws and copies on Graphite. A draw per level is a pass load and store each on a tiler (inference) |
| Atlas full mid-frame | the forced flush can split a render pass, which costs a tiler a store and a load (inference) |
| Distance-field maximum | 384 px on Android, above other platforms |
| Text sub-runs, shadows, image cache | nothing specific to Vulkan or tilers found |

## Looked for and not found

- A test in Skia that drops LCD text on a non-opaque target.
- A shadow cache in Blink's paint code, or a fast path for inset shadows.
- Chromium turning on `fSupportBilerpFromGlyphAtlas`, in the files read.
- The value of `kDefaultWorkingSet` (the image cache's default byte
  budget), which is defined outside the files read.
- Any measured cost for any item here except the Mali remark: no timings
  were run or found.
- History and dates of the changes (log pages are disallowed).

## Contradictions between sources

- The brief places Chrome's UI shadows in `ui/compositor_extra/shadow.cc`
  and `ui/gfx/shadow_util.cc`. Neither exists at HEAD; the code is in
  `ui/decoration/`.
- "Blurred masks are cached" (Ganesh) holds for keyed shapes only: inset
  shadows are volatile paths and miss it.
- `text-shadow` has two different results in one element: per-glyph blur
  for the text, a true layer blur for its underline.

## Leads for other areas

- Cost work: outer against inset `box-shadow` at the same radius is a
  clean test of analytic blur against layer blur.
- Retention: glyphs are where Skia retains filtered coverage by default;
  the price is that sigma is in the key, so an animated blur misses every
  frame. Chrome's cross-fade of two nine-patches is the cheap alternative.
- API: a retained slug that draws nothing under the wrong matrix puts the
  validity rule on the client.
