# Findings: a Rust UI framework on retained rasters; scrolling; text

Status: Findings (2026-12-21)
Charter: [spinext-applications.md](spinext-applications.md), study B (D-94) ·
Gathering notes: [b-ui-text.md](spinext-applications-notes/b-ui-text.md) ·
Nothing was built or timed for this study.

## Summary

1. **Masonry on Vello.** Masonry (the widget toolkit under Xilem) caches a
   recording per widget, yet re-appends all of them and has Vello rasterize
   the whole window every frame; a scroll skips only the paint callbacks.
   This repository's text desktop costs the compute Vello 5.8 to 7.8 ms a
   frame; on Spinext the scroll is a *move frame* of about 1 ms. Retained
   rasters for text and vector UI; compositor layers where a move frame is
   itself expensive, for other sessions' content, and for effects.
2. **Outlines every frame** are feasible but cost 2 to 3 times the GPU, and
   practice has settled on a cache. Spinext's glyph raster is such a cache
   with an atlas's key; it is larger than an 8-bit atlas cell below about
   80 px and smaller above. CJK multiplies bytes per glyph and glyphs held,
   and needs an eviction rule the retention layer lacks.
3. **Glyph, Line, Paragraph** differ in the unit that becomes a fill. Glyph
   wins only in frames that make rasters (11,693 segments against 73,709);
   with nothing new it is equal or slower. A production UI is Glyph.
4. **Concatenating rasters** is exact (Line's pixels) and cheap to make, but
   its gain is already measured as Line against Glyph with nothing new: 0.09
   of 1.07 ms on `metal`, 0.23 of 0.75 ms on `simd`. Measure first.

## Conventions

[M] measured in this repository (file, table); [R] read here; [S: key]
sourced from the web, read 2026-12-21; [V] Vello at `9f56470`, path:line;
[I] inferred, arithmetic given. Machine: M1 Max; "b2b" is back to back.
Scenes: the test kit's desktop, 1280 × 800, three windows
(`spinext/crates/spinext-testkit/src/multiapp.rs`). Reports, in
`spinext/reports/`: `s4-perf` s4-metal-performance.md, `s4-timing`,
`s2-meas` s2-measurements.md (data `s2-data/frames.tsv`), `sp1`
sort-passes.md, `rs1` prepare-restructure.md, `tl` timeline.md, `g7`
gpu-transform-g7.md, `vs` vello-scenes.md; `soa`
[gpu-2d-state-of-the-art.md](gpu-2d-state-of-the-art.md). s4-timing's walls
are 1.60 to 2.27 times the b2b harness's [R, design/012 "Terms"].

Web keys (`main` or `HEAD` on the day; read through a fetcher that excerpts,
only X-compose whole). X-* are files under
`https://raw.githubusercontent.com/linebender/xilem/main/`: in
`masonry_core/src/`, X-paint `passes/paint.rs`, X-compose
`passes/compose.rs`, X-ctx `core/contexts.rs`, X-text `core/text.rs`, X-pass
`doc/pass_system.md`; in `masonry/src/widgets/`, X-portal `portal.rs`, X-vs
`virtual_scroll.rs`; X-winit `masonry_winit/src/event_loop_runner.rs`;
X-readme `README.md`. IV `https://docs.rs/imaging_vello/latest/imaging_vello/`.
N100 `https://linebender.org/blog/next-100-guis/`. SK-sub and SK-glyph:
`src/text/gpu/SubRunContainer.cpp` and `src/core/SkGlyph.h` under
`https://skia.googlesource.com/skia/+/HEAD/`. CC
`https://chromium.googlesource.com/chromium/src/+/main/docs/how_cc_works.md`.
WR `https://source.firefox.dev/docs/gfx/RenderingOverview.html`. FL
`https://api.flutter.dev/flutter/widgets/RepaintBoundary-class.html`. ZH
`https://en.wikipedia.org/wiki/Chinese_character_frequency`.

## 1. Masonry on Vello, and the same frames on Spinext

### What a Masonry frame does

Xilem is the reactive layer; Masonry holds "a retained widget tree" and runs
passes over it [S: X-readme]. A redraw happens on request, not continuously
[S: X-winit], and runs:

- **Compose**: for widgets whose transform changed, set the window transform
  and bounding box [S: X-compose, lines 26-55]. "Transform-only presentation
  changes (e.g. scrolling) should request compose" [S: X-pass].
- **Paint**: `scene_cache: HashMap<WidgetId, (Scene, Scene, Scene)>` holds
  recordings (of the `imaging` crate; not pixels). A widget's paint callback
  runs only if it requested paint. Then every widget that is not stashed has
  its cached recordings appended to a new scene under its transform
  (`append_transformed`), every frame; the file carries "TODO - Handle
  damage regions" [S: X-paint].
- **Render**: one more scene (a window-sized fill, then the root and overlay
  scenes replayed) goes to `render_source_into_texture`; the default
  renderer is `imaging_vello::VelloRenderer` [S: X-winit], built on "`vello`
  + `wgpu`", the compute renderer [S: IV]. No damage, no partial present.
- **Vello**: resolve copies each glyph's cached outline encoding into the
  scene buffer once per occurrence [V, `vello_encoding/src/resolve.rs:
  213-262`; the key is font, glyph, size, style and hint, not position,
  `.../glyph_cache.rs:243-255`]; every compute stage then runs over the whole
  scene and target (`RenderParams` has no region [V,
  `vello/src/lib.rs:357-369`]). Nothing rasterized is kept.
- **Text**: `render_text` hands each glyph run to the painter as glyph ids
  and positions, and "does no caching" [S: X-text].

**Scrolling.** `Portal` changes its viewport position, requests compose, and
in `compose` sets its child's scroll translation; its `paint` is empty and
its clip is its own rectangle [S: X-portal].
`set_child_scroll_translation` rounds (`translation.round()`);
`set_animated_child_scroll_translation` does not, "for intermediary scroll
values during scroll animations" [S: X-ctx]. `VirtualScroll` adds and
removes children at the edges and stashes the rest [S: X-vs]. So a scroll
frame runs no paint callback and no text layout, and still re-appends,
re-encodes, re-resolves and re-rasterizes the window: Vello's full frame.

**What that costs here.** The compute Vello's full frame of the text desktop
is 7.76, 5.83 and 5.88 ms wall b2b (Glyph, Line, Paragraph) with 1.24 to
1.94 ms of GPU [M, s4-perf "Goals table"]; CPU 0.75 to 0.88 ms, of it encode
0.19 to 0.23 [M, soa 3.4]; `vello_hybrid` 4.56 to 4.61 ms. Keeping the
encoded scene and re-appending it would save little where the GPU is the
cost: Tiger 3.51 against 3.64 ms [M, vs]. **Caveat:** the harness gives
Vello every glyph occurrence as a plain path, no glyph run and no glyph
cache [R, `plan/decisions.md:305`]; and no Masonry frame's timing was found.

### The same frames with retained rasters

| Frame | Spinext `metal`, wall | What is made |
|---|---|---|
| Scroll 5 px, document window | 1,430 to 1,670 µs [M, s4-timing "Scroll"]; 0.7 to 1.0 ms b2b [I: ÷ 1.6 to 2.27] | per step, mean (most): Glyph 3.4 (35) segments, Line 347.5 (2,073), Paragraph 217.5 (6,307) [M, s2-meas 5c] |
| Typing step | 451 to 594 µs b2b [M, sp1 "after"] | Glyph nothing; Line one line |
| Nothing new: 640 × 400 damage; whole surface | 0.70 to 0.75 ms; 0.98 to 1.07 ms in place [M, s4-perf] | nothing |
| Every fill new, paths prepared | 1.71 (Glyph), 2.67, 2.73 ms [M, sp1] | all; prepare adds 0.10 to 0.17, 0.56 to 0.64 ms [M, rs1] |

`simd` (8 threads) does the scroll step in 349 to 679 µs [M, s4-timing]. A
whole-pixel scroll of a text window is thus 3.5 to 11 times cheaper than the
compute Vello's frame of the same desktop [I: 5.8 to 7.8 ms over 0.7 to
1.67 ms; conditions differ].

- **Fractional offsets** make every moved fill new (R10): `fracpan` is 1,850
  µs against `move`'s 824 on Tiger, 47.5 against 4.4 ms on Paris [M, g7].
  Kept vertical phases restore the reuse, at up to 4 times the rasters: a
  list scrolled 2.25 px a step repeats its fills every four steps, and Glyph
  then makes 1.0 new fill a step [M, s2-data `scroll_fractional`]. Masonry's
  rounding gives whole offsets at rest (in which unit was not established).
- **New content at the edge** is the table's last column: Glyph places
  rasters it holds; Paragraph makes a paragraph at once.
- **Clips.** A Portal's rectangle is the instance clip rectangle (R12), at
  no keys. A rounded clip is a group clip (R13, R48): 0.19 to 0.27 of the
  rounded scenes' keys, a median 22% more place and sort [M, s4-timing 5].

### The compositor alternative

Cache the scrolled content as pixels and move the image. Chromium scrolls on
the compositor "without involving Blink", in GPU tiles "roughly viewport
width x one quarter viewport height" rasterized before they are shown [S:
CC]; WebRender can "directly update an offset of some layer and recomposite"
[S: WR]; Flutter's engine "may choose to pay a one time cost of rasterizing
and caching the pixel values of the subtree" [S: FL]. Vello's author: layers
"can dramatically improve performance", but "have a RAM cost" and "using
too many layers can actually slow things down" [S: N100]. Flatland composes
images this way; Shapeland keeps it open [R, `plan/background.md`].

| | Retained rasters, move frame | Cached image per region |
|---|---|---|
| Memory | 0.48 MB of entries for this desktop's 390 fills [I: 30,057 × 16 B; M, s2-data] | 4 B a pixel: 4.1 MB at 1280 × 800, 33 MB at 3840 × 2160, per layer [I] |
| Scroll frame | 1 ms here; 4.4 and 8.1 ms on Paris at the two sizes [M, g7 `move`] | one quad; none of the client's work if the system compositor moves it |
| Edge; zoom | rasters enter as needed; every fill new | tiles rasterized ahead, or late; resampled (soft), then re-rastered |
| Fractional offset | new rasters, or kept phases | resampled text blurs; systems snap [R, [subgraph-reuse.md](subgraph-reuse.md) 3] |

**Choice** [I]. Text and ordinary vector UI: retained rasters moved by whole
device pixels (snap text; keep 2 or 4 y phases only if judder shows). An
image cache inside the renderer would save at most half of a 1 ms scroll,
since Spinext's smallest frame is 0.5 ms and `vello_hybrid`'s floor is 0.28
ms GPU plus 0.3 ms CPU [M, soa 3.3]. Cached images composed by a
compositor: content whose move frame is many milliseconds (Paris-like art,
deep translucent stacks), effects that need pixels anyway, another
session's content (Flatland's case), and motion the system compositor can
carry while the client sleeps.

### What Spinext would need, and what maps

- **Maps.** Recordings re-made only on `request_paint` are the invalidation
  signal a retention layer needs. Compose's transform is the instance
  offset; scroll is already transform-only and rounded. A stashed widget is
  a key not requested. Glyph runs arrive as ids and positions (Glyph's
  input). Compose's bounding boxes are a source of damage.
- **Does not map.** Transforms are unsnapped affines: a scale, rotation or
  animated fractional translation makes a subtree's rasters new each frame.
  Strokes must be expanded by the caller; gradients, images and effects are
  non-goals [R, design/003 "Non-goals"; OQ-25]. Hinting would be the
  adapter's. Masonry gives no damage: every frame is whole-surface (1 ms).
- **API.** (a) An adapter that lowers a recording to a per-widget list of
  (raster key, offset, colour, clip, group); today the caller rebuilds every
  instance each render [R, design/012 "What is retained today"]. (b)
  design/015's layer with a keep rule other than retiring what a frame did
  not request (its options (b), (c); not built). (c) One flattened path a
  glyph, rasterized per size and phase by the second preparation
  (`rasterize_flat(FlatId, M, t)`). (d) A presentable target (OQ-24).

**Largest uncertainty:** no measured Masonry frame; `imaging_vello`'s source
was not read, nor whether any backend turns on Vello's glyph atlas.

## 2. Outlines every frame, or a cache of rendered glyphs

**Established practice.**
- Skia: the atlas ("direct mask") path "should be the 99.99% case"; glyphs
  over 256 px a side fall through to paths; 2 bits of subpixel position an
  axis [S: SK-sub; SK-glyph `kSkSideTooBigForAtlas`, `kSubPixelPosLen`].
  WebRender: "GPU text rendering assumes that the individual font-glyphs
  are already available in a texture atlas" [S: WR].
- Vello's roadmap: dynamic text is feasible "at full frame rate, but it is
  more efficient to cache the glyphs" [V, `doc/roadmap_2023.md:88-94`];
  outlines are "best optimized for large text, animation" [V,
  `doc/vision.md:92`]. Its `glifo` crate caches rendered glyphs in an atlas
  keyed by font, glyph, size, hinting and 4 horizontal subpixel buckets,
  evicts after 64 unused frames, draws glyphs above 128 ppem directly [V,
  `glifo/src/atlas/key.rs:20-24`, `atlas/cache.rs:64-69`], and is off by
  default in both sparse-strip renderers [V, under `sparse_strips/`:
  `vello_cpu/src/render.rs:457`, `vello_hybrid/src/scene.rs:765`].
- The other side ships too: the compute Vello, and Masonry on it; Slug
  computes coverage from curve data in the fragment shader [R, soa 1.4,
  second-hand].

**The trade, per glyph occurrence.**

| | 8-bit atlas | Spinext glyph raster, placed | Outline every frame |
|---|---|---|---|
| Key | glyph, size, phase | glyph, size, 4 x phases [R, `multiapp.rs:58-63`] | none |
| Per occurrence a frame | a textured quad; no figure found | 20 to 35 ns CPU and at most 2.4 to 4 edge keys [I, below] | flatten and rasterize |
| First use | raster and upload | 385 fills: 1.09 ms `simd`, 1.44 ms `metal` [M, s4-timing 6]; prepare 0.10 to 0.17 ms [M, rs1] | none |
| Bytes at 14 px | 0.15 KB [I: 11 × 14 with padding] | 0.6 to 0.75 KB [I, below] | outline |
| Zoom, rotation | new cells or resampling | new rasters | free |
| Hinting, LCD | natural | hinted outlines as fills; no LCD (one coverage a pixel) | awkward |

- **Bytes.** Line stores 97,097 entries and Glyph 30,057 for the same
  desktop (Noto Sans) [M, s2-data, frame 0]; the difference is the
  occurrences less the distinct glyphs, 1,642 to 1,973, so 34 to 41 entries
  of 16 bytes [R, `spinext-core/src/layout.rs:220`] a 14 px glyph [I]. With
  entries ∝ size and cells ∝ size² [I]: 28 px 1.3 against 0.5 KB; 56 px 2.6
  against 1.9; 112 px 5.2 against 7.2. Entries of 8 bytes would move the
  crossing to about 40 px.
- **Per occurrence.** `frame_cpu` of the churn block is 80.9 to 112.1 µs on
  Glyph and 40.1 to 42.3 on Line, 2,014 instances apart [M, tl; Glyph's rows
  carry the verdict `drift`]. Edge keys: 5,437 (T = 16) and 8,904 (T = 8)
  over 2,223 instances [M, s4-timing 7]; a key costs 8 to 18 ns [I:
  (2,093 − 1,440) µs over 36,095 keys, and ÷ 1.6 to 2.27]. Of the order of
  50 to 100 ns an occurrence a frame.

**Answer.** Settled for upright UI text at fixed sizes: cache. From outlines
the compute Vello spends 1.96 ms of GPU and 0.85 ms of CPU a frame on Glyph
[M, soa 3.4]; Spinext places the same content from rasters in 0.69 to 0.78
ms of GPU [M, s4-perf]. Outlines win while text zooms or rotates and at
display sizes, where the systems above stop caching (128 ppem, 256 px).
Spinext's rasters are a cache with an atlas's key and an atlas's weakness
under zoom; they add exact whole-pixel placement with no texture sampling.

**CJK** [I unless marked].
- Glyphs held: 590, 940 and 2,400 characters cover 80%, 90% and 99% of
  text; 3,000 cover 99.51% [S: ZH]. This harness: 69 characters.
- Bytes: an ideograph at 16 px has strokes through most of its box, so up
  to 256 entries, 4 KB, against a 0.3 KB cell: 12 times (a bound). 3,000
  glyphs: 12 MB against 1 MB. Affordable on a desktop; unmeasured. One x
  phase suffices if full-width advances are whole pixels (assumption).
- First use: 1,000 new ideographs at 4 times the Glyph batch's 108 pieces a
  fill (assumption; no source gives segments per glyph) are 430 k pieces,
  about 6 ms once at Line's 14 ns a piece [I; M, s4-timing 6].
- Eviction: design/015's layer retires every raster a frame does not
  request. Latin glyphs are nearly always on screen; ideographs leave and
  return, so that rule re-rasterizes them on each scroll back.

**Largest uncertainty:** no figure for an atlas blit per glyph, so the
per-occurrence comparison is unmeasured; the CJK figures are bounds, and no
source was found of a renderer choosing outlines because of CJK.

## 3. Glyph, Line and Paragraph

**Definitions** [R, `multiapp.rs:58-68, 992-1108`]. The same layout (advance
widths; x rounded to a quarter pixel, the baseline to a whole pixel), fonts,
sizes, culling and scene. **Glyph**: one fill per (glyph, size, x phase),
the phase folded into the path; every occurrence an instance at a
whole-pixel offset. **Line**: one fill per line, all its outlines in one
path. **Paragraph**: one fill per paragraph.

| | Glyph | Line | Paragraph | Source |
|---|---|---|---|---|
| Instances / fills | 2,223 / 385 | 209 / 122 | 194 / 107 | [M, s4-timing 6] |
| Segments, every fill new | 11,693 | 73,709 | 78,165 | same |
| Prepare, µs | 97 to 167 | 562 to 615 | 597 to 640 | [M, rs1] |
| Rasterize all, `metal`, µs | 1,437 | 2,519 | 3,668 | [M, s4-timing 6] |
| Every fill new, paths prepared, µs | 1,713 | 2,666 | 2,728 | [M, sp1] |
| Nothing new, whole, ms | 1.07 | 0.98 | 0.98 | [M, s4-perf] |
| The same, `simd`, T = 8, µs | 751 | 525 | 525 | [M, s4-timing 1] |
| Typing step, segments made | 0 | 1,167 | 3,018 | [M, s2-meas 5c] |
| Typing step, `metal` b2b, µs | 494 to 516 | 451 to 533 | 554 to 594 | [M, sp1] |
| Typing step, `simd`, µs | 191 to 250 | 46 to 89 | 121 to 143 | [M, s4-timing 1] |
| Scroll step, T = 8, `metal`; `simd`, µs | 1,605 to 1,670; 644 to 679 | 1,488 to 1,644; 376 to 390 | 1,521 to 1,642; 367 to 380 | same |
| Keys, whole, T = 8 / 16 | 53,691 / 16,971 | 51,848 / 14,794 | 51,848 / 14,621 | [M, s4-timing 7] |

**Why Glyph is faster, and when.** Yes, it is the reuse. With every fill
new, Glyph flattens and rasterizes each distinct glyph once, Line every
occurrence: 6.3 times the segments. The repository's documents say so:
prepare is 52% of Glyph's CPU and 72% of Line's in a full redraw [M,
s4-perf]; "Per glyph, typing rasterizes nothing here" because "every typed
glyph's raster is already held" [R, s2-meas 5]; "the glyph cache grows with
distinct glyphs, not with text" [R, s2-meas 6]. With no fill new the order
reverses: Glyph carries 10.7 times the instances, costs 0.09 ms more on
`metal` and 0.23 ms more on `simd`, and its `simd` typing step is slower
than Line's although Line rasterizes a line. On `metal`, typing and scroll
steps do not separate the three: place and sort are 0.56 to 0.74 of the GPU
time of every damage-sized frame at nearly any key count [M, s4-timing 3].

**Production UI.** Glyph: its key is that of glifo's atlas and Skia's masks.
The compute Vello's glyph run is a mix: outlines cached per glyph, but one
path a run [V, `resolve.rs:213-225`], so it fills and re-rasterizes like
Line. Line is the right unit when positions leave the phase grid (rotated
or skewed text, fractional baselines), when glyphs overlap under opacity
(separate instances blend the overlap twice; one fill unions it), and for
display text whose glyphs do not repeat. Paragraph has no measured
advantage over Line but 15 fewer instances, and makes a paragraph at once.

**Largest uncertainty:** one layout without shaping or kerning, 69
characters; synthetic glyphs in S4, Noto Sans in S2.

## 4. A concatenate-rasters operation

**Is the sum the merged path's raster?** A raster value is, per pixel, the
sum of the covers and areas of all pieces of all segments (R29); a piece
depends only on its own segment (P1); adding whole pixels to every vertex
only moves the value (P2). So for prepared fills S_k at whole-pixel offsets
d_k:

    Σ_k shift(value(S_k), d_k) = value(⋃_k (S_k + 32·d_k))

exactly, in integers [I, from R29, P1, P2]. Consequences:

- **It gives Line's pixels, not Glyph's.** Glyph blends adjacent glyphs one
  after another; one raster sums their coverage first. They differ on 2 to
  8 pixels of 1,024,000 by at most 7 levels [M, s2-meas 5].
- **Against the merged path** the only gap is preparation. Preparing a path
  moved by d equals preparing it and adding 32·d in exact arithmetic (R19
  uses differences; R20's rounding commutes with whole shifts), but f64
  coordinates round differently when the offset is added before or after
  scaling, which can move a vertex across an R20 tie or a curve across an
  R19 count. Rare, uncounted. Line and Paragraph, which differ this way in
  y, were byte-identical in every frame [M, s2-meas 5]: evidence, not proof.
- **Fill rules.** The value carries no rule (R29); the rule acts on the
  summed V (R32, R33). NonZero: overlapping glyphs union, and glyphs wound
  in opposite directions cancel where they overlap, both as in the merged
  path (the second unlike Glyph). EvenOdd: every overlap is a hole. The
  harness makes every fill NonZero [R, `multiapp.rs:821`].
- **Phases** are untouched: members are the (glyph, size, phase) rasters,
  offsets whole pixels. Cover and area pairs add; 8-bit coverage would not.

**What the spec would have to add.** Perhaps nothing normative: for any
union there is a valid fill with exactly those prepared segments (a polyline
on the 1/32 grid; R19 leaves lines alone and R20 rounds grid points to
themselves), so the result is the raster of a fill (R11) and R30 lets it be
built any way, provided the union stays inside R7, R8 and R21 and reports
their errors. To name it in the scene model: a *composite fill* beside R10's
two forms (a rule and a list of rasters at whole-pixel offsets), a property
stating the identity, and a conformance item beside R47's for R30.

**Cost.** A stored raster is rows of 16-byte entries (column, cover, area,
running cover) and a row table [R, `layout.rs:220-233`]. A closed fill's
covers sum to zero in every row (P3), so where two glyphs' columns do not
interleave in a row the second's running covers are already right: a copy
with the column shifted. Shared columns need those entries merged; here that
is 13 to 50 extra blends a frame [M, s2-meas 5]. The general form exists: a
chunked fill's partial sums are merged by sorting keys by pixel [R,
`spinext-metal/src/raster.rs:18-22`].

| | From the merged path | By concatenation |
|---|---|---|
| A typed line | prepare up to 1,990 segments, 15 µs [I: 7.6 to 8.3 ns a segment, rs1], queue, flush | copy up to 2,647 entries, 42 KB [M, s2-data] |
| A page of lines | 0.95 ms more frame than Glyph [M, sp1], 0.45 ms more prepare [M, rs1] | copy 97,097 entries, 1.55 MB; tenths of a ms [I, unmeasured] |
| Stored | 97,097 entries | the same, and the glyphs' 30,057 |

On `metal` the copy reads entries the GPU wrote, so a line whose glyphs are
in this frame's flush waits a frame or needs a kernel (count, scan, write).

**What it would save** is bounded by existing measurements, because the Line
scene is the concatenated scene:

- Placements 209 against 2,223. Keys 3.4% fewer at T = 8 and 12.8% at
  T = 16; edge keys 21% and 40% fewer; most keys in a tile 12 → 10 and
  19 → 12 [M, s4-timing 7].
- Nothing new: 0.09 of 1.07 ms on `metal` [M, s4-perf]; 0.23 of 0.75 ms on
  `simd` [M, s4-timing 1]. CPU per instance: 20 to 35 ns on `metal`
  (section 2), about 110 ns on `simd` [I: 226 µs over 2,014].
- Typing step: nothing on `metal` (Line 451 to 533, Glyph 494 to 516 µs).
- Scroll: nothing established on `metal`; 0.27 to 0.30 of 0.65 ms on `simd`.
- Against Line from paths: 1.4 ms a page (above), which Glyph also avoids.

So today it buys under a tenth of a `metal` frame at 2,223 glyphs, a third
of a `simd` frame, and correct unions for translucent overlapping text; it
costs 3.2 times Glyph's stored entries and a second cache to invalidate on
every edit. At 20,000 glyphs (a dense 4K editor) the CPU term alone is 0.4
to 0.7 ms on `metal` [I], where it starts to matter. A persistent key index
(design/012 piece 3, deferred) attacks the same cost for all content.

**The measurement that settles it:** frame time against glyph instances for
Glyph and Line with nothing new (proposal 1); under about 5% apart at
production densities, do not build it. **Largest uncertainty:** that slope
at 10 to 100 times this scene's glyphs.

## Proposals, ranked

1. **A dense-text block and a fair Vello text baseline** (measurement,
   design/009's harness). Glyph and Line at 2,000, 8,000 and 32,000 glyph
   instances; frames with nothing new, move and typing; `metal` and `simd`.
   Beside them `vello_hybrid` and `vello_cpu` through their glyph-run
   builders with `.atlas_cache(true)` and without, and the compute Vello's
   `draw_glyphs`. Gives the ns per occurrence sections 2 and 4 lack.
2. **A glyph pool in the retention layer** (design, extends design/015):
   keys (font, glyph, size, x phase, optional y phase), one flattened path a
   glyph, a keep rule with a byte budget. First an S2-style count on a CJK
   page: distinct glyphs, entries a glyph at 16 and 32 px, pool bytes, misses
   per scroll step under each rule.
3. **A scroll policy** (decision, then measurement): snap scrolled content
   to whole device pixels, 2 or 4 kept y phases as the option; time
   `scroll_fractional` under each. With study A, state when a region becomes
   a compositor layer: its move frame against a layer's memory and floor.
4. **Concatenation, cheaply first**: on `cpu`, count the corpus's text lines
   whose summed glyph values differ from the Line fill's value; read
   proposal 1's slope; only then a design (the composite fill, the copy in
   the layer), judged on µs a line and bytes held.
5. **A paper mapping of `imaging` onto Spinext** (design note): which paint
   operations of Masonry's own widgets lower to fills, rectangle clips and
   groups, counted; the adapter's shape follows.

## Not determined

- Any timing of a Masonry frame, of Vello's glyph-run and atlas paths on
  this machine, or of an atlas blit per glyph anywhere.
- `imaging_vello`'s source; whether Masonry's Vello (0.12 per IV) differs in
  these paths from `9f56470`; the unit of Masonry's scroll rounding.
- Segments per CJK glyph; distinct glyphs on a real CJK page; this desktop's
  split of entries between shapes and text; Impeller's and DirectWrite's
  glyph caches (search summaries only in the notes; not used above).

## Corrections to the gathering notes

- Portal (2.2): the notes miss that `set_child_scroll_translation` rounds
  and that an unrounded variant exists for scroll animations [S: X-ctx].
- "The GPU pipeline sees every glyph instance as a path" (2.1): it is one
  path a glyph run, of many outlines [V, `resolve.rs:213-225`].
- The full-redraw and prepare figures (1.2) are S4's and superseded:
  prepare is 2.0 to 2.9 times faster since `sq1.md` and faster again since
  rs1; the paths-prepared frame is 1.71, 2.67, 2.73 ms [M, sp1], not 1.96,
  2.85, 2.89; typing is 451 to 594 µs b2b for all three [M, sp1].
- Scroll keys at T = 8 are 25,382 to 28,593, not "about 26,000 to 28,600".
- `render_text` (2.2): on `main` the chain is `.pixel_snap(..)` ...
  `.fill_glyphs(..)`; the notes describe the 0.5.0 docs. Chromium's document
  says its raster-scale heuristics "aren't perfect", not "delicate" [S: CC].
- Confirmed as written: Skia's sub-run order and 256 px limit; glifo's key,
  defaults and opt-in; the Vello roadmap and vision quotes; the Chinese
  frequency figures; WebRender's and Flutter's statements.
