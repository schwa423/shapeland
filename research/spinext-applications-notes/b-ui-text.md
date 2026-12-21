# Study B gathering notes: UI framework, scrolling, text

Gathering only: what sources say, where, what could not be found. No
synthesis. Tags: [R] repo file read, [V] Vello checkout read (revision
9f56470, commit dated 2026-08-01), [W] web page read, [S] web search
result summary only (page not read; weaker). Today is 2026-12-21.

## Part 1. This repository

### 1.1 What Glyph, Line and Paragraph are (harness code)

- `Granularity` (`spinext/crates/spinext-testkit/src/multiapp.rs:58-68`)
  has three values. Glyph: "One fill per (glyph, size, horizontal
  phase), with 4 phases: the glyph's x position rounded to a quarter
  pixel, the fraction folded into the path. Every occurrence is an
  instance of the shared fill at a whole-pixel offset." Line: one fill
  per line holding all its glyph outlines. Paragraph: one fill per
  paragraph. [R]
- Phases: `GLYPH_PHASES: u8 = 4`
  (`multiapp/text.rs:~340`); the layout rounds each pen position to the
  nearest 1/4 pixel. [R]
- Interning: `FillTable::intern` (`multiapp.rs:818-834`) keys fills by
  exact path content (`content_key`, `:776-815`), so the same content
  always gets the same `FillId`. Text has a second cache,
  `FillTable.text: HashMap<TextKey, FillId>` (`:773`), with
  `TextKey::Glyph(glyph, size, phase)`, `TextKey::Line(String, size)`,
  `TextKey::Paragraph(Vec<String>, size, line_height)` (`:759-763`). [R]
- Glyph path (`glyph_fill`, `:992-1008`): the glyph outline scaled by
  size and shifted by phase/4 in x, interned once per
  (glyph, size, phase); every occurrence pushes an instance at
  `x + g.x` (whole pixel) with key from the character index
  (`:1078-1089`). Line (`line_fill`, `:1025-1034`): one path of the
  whole line's outlines; one instance per line (`:1091-1100`).
  Paragraph (`paragraph_fill`, `:1036-1052`): one path of all lines
  at `l * line_height`; one instance per paragraph (`:1101-1108`). [R]
- Shared by all three: the same `layout()` call (advance widths, no
  shaping, no kerning: `text.rs:3`), the same fonts and sizes
  (BODY 14 px / line height 20, HEADING 22 / 30:
  `multiapp.rs:270-277`), the same culling to the window content area
  (`:1071`), the same scene (wallpaper, launcher, three windows,
  system UI: `:4-22`), the same fill interning and instance keys.
  Differs: the unit of fill (hence fill count, segments per fill, and
  how much re-prepares or re-rasterizes when text changes), and
  glyph positions: Glyph and Line/Paragraph both use quarter-pixel x
  phases, but in Line/Paragraph the phase is folded into one big path
  (`text_path`, `:1011-1023`) while in Glyph each phase is its own
  shared fill. [R]
- Character set is `CHARSET` of 69 characters
  (`multiapp/text.rs:17`); synthetic glyphs are the default
  (`TextSource::Synthetic`, `multiapp.rs:134`); real Noto Sans is
  optional (`noto_sans()`, `:144`). The S4 timing reports state
  "multi-app scenes use synthetic glyphs" (`spinext/reports/s4-timing.md:54`);
  S2 workload data uses Noto Sans (`multiapp.rs:106-107`). [R]
- Scene size, 1280 x 800, 3 windows: Glyph 2223 instances / 385 fills /
  11,693 segments / 41,609 pieces; Line 209 / 122 / 73,709 / 180,876;
  Paragraph 194 / 107 / 78,165 / 190,981
  (`spinext/reports/s4-timing.md:81-84`, table at `:528-540`; "30
  segments per fill on average" for Glyph, 600 to 731 for Line and
  Paragraph, `:546-548`). With real Noto (S2): glyph 2241 instances,
  line 209 (`spinext/reports/s2-measurements.md:~395`); "per glyph the
  held segments grow 1.21 times against 1.90 per line: the glyph cache
  grows with distinct glyphs, not with text" (`:~409`). Distinct-glyph
  count of the Glyph scene is not stated as a number in the files read;
  385 is the total fill count (text plus shapes). [R]
- Sizes in the scene: 14 px body, 22 px heading, title and label sizes
  via `TextStyle::single(size)` (`multiapp.rs:1113-1121`); other sizes
  at `:468` (64) and `:566` (48) were not traced. [R]

### 1.2 Measured costs (all [R]; M1 Max, medians)

Full redraw, `metal`, back to back, with copy back, ms
(`spinext/reports/s4-metal-performance.md:346-359`, "Where a full
redraw's time goes"; same data in `design/012-spinext-retention.md:145`):

| Scene | wall | prepare (CPU flatten) | rest of CPU | gpu_render |
|---|---|---|---|---|
| Glyph b2b | 2.46 | 0.46 | 0.42 | 1.31 |
| Line b2b | 5.62 | 2.39 | 0.93 | 1.69 |
| Paragraph b2b | 5.86 | 2.52 | 0.98 | 1.73 |
| Glyph, 16.7 ms cadence | 6.40 | 1.45 | 1.22 | 2.69 |
| Line, 16.7 ms | 9.91 | 4.19 | 1.54 | 3.20 |
| Paragraph, 16.7 ms | 10.49 | 4.17 | 1.62 | 3.89 |

Prepare is 52% of Glyph's CPU and 72% of Line/Paragraph's (`:361-371`).
Full redraw with paths retained (no prepare): 1.96, 2.85, 2.89 ms b2b
(`:~321-327`, `design/012:146`).

Prepare alone (`spinext/reports/prepare-restructure.md:47-53`, us per
frame, before -> after): Glyph 223.5 -> 166.8 one-shot, -> 97.2 reused
scratch; Line 849.9 -> 614.8 / 562.3; Paragraph 883.9 -> 639.5 / 596.5.
Note: these are the `prepare` pass over all fills; the same report
says reused scratch "adds most on Glyph (many small fills, so
allocation is a larger share)". [R]

Retained and damage-sized frames, `metal` wall, ms, b2b
(`s4-metal-performance.md:~296-310`): retained whole surface 1.07 /
0.98 / 0.98 in place (Glyph / Line / Paragraph), 1.16 / 1.07 / 1.07
with copy back; retained 640 x 400: 0.71 / 0.70 / 0.71 in place. [R]

Typing step (design/012:142; `spinext/reports/s4-timing.md:196-222`,
`metal` wall us, T=8, step 15): Glyph step 15: 598 (keys 74, place 117,
sort 139); Line 533 (keys 938); Paragraph 895 (keys 1,941). Ranges for
all steps in design/012: 533 to 1,102 us; Line's typing step flattens in
61 us (design/012:142, "fp1"). `simd` wall for the same steps is
lower: Line 87, Paragraph 121 us; `cpu` Line 442 us. In S4's "which
renderer is fastest" table, typing steps: `simd` fastest on 14 of 18,
`cpu` on 4, `metal` slowest on 10 (`s4-timing.md:~612`). [R]

Scroll and drag (move) steps, `metal` wall us, step 15, T=8
(`s4-timing.md:~230-262`): Glyph 1,5xx to 1,7xx (rows at `:224-229`:
1,605 / 1,658 / 1,670 for steps 1/15/29 at T=8), Line 1,623, Paragraph
1,642; `simd` 376 to 400 us; `cpu` ~10,000 us. design/012:143 gives
"Move (scroll, drag) 1,430 to 1,967 us wall; place 152 to 343, sort 232
to 375". Scroll keys: ~26,000 to 28,600 at T=8 (about 0.49 to 0.52 of
whole-surface keys): `s4-timing.md:605-612`. `simd` is fastest on all
18 scroll and all 18 drag steps; `metal` is 2.44 to 4.73 times the
fastest on scroll (`:~613`). [R]

What S2 says typing and scrolling re-rasterize, T=8 per step
(`spinext/reports/s2-measurements.md:~345-362`): typing glyph: 0.0
raster segments, 0.0 raster keys, 67.3 instances in damage; line: 1,166.9
segments (max 1,990), 79.6 raster keys; paragraph 3,018.3 segments (max
4,062), 208.9 keys. Scroll glyph: 3.4 raster segments (max 35); line
347.5 (max 2,073); paragraph 217.5 (max 6,307, "a paragraph at once").
Instances in damage while scrolling: glyph 1841.9, line 115.8,
paragraph 98.9. [R]

Vello comparison on the same Glyph/Line/Paragraph scenes, wall ms, b2b
(`s4-metal-performance.md:300-316`, design/007 "Goals table"):

| Scene | `vello_hybrid` full | compute Vello full | `metal` full-new | `metal` retained whole |
|---|---|---|---|---|
| Glyph | 4.61 | 7.76 | 2.46 | 1.07 / 1.16 |
| Line | 4.56 | 5.83 | 5.62 | 0.98 / 1.07 |
| Paragraph | 4.59 | 5.88 | 5.86 | 0.98 / 1.07 |

At 16.7 ms cadence: Glyph 7.29 / 8.81 / 6.40; Line 7.17 / 7.57 / 9.91;
Paragraph 7.26 / 7.53 / 10.49. `vello_hybrid` with caller culling to a
640 x 400 window: Glyph 3.42, Line 3.70, Paragraph 3.66. GPU per frame:
`vello_hybrid` 0.32 ms, compute Vello 1.24 to 1.94 ms (`:~337-338`). [R]

Earlier hybrid timing detail (`research/gpu-2d-state-of-the-art.md:24-34,
270-276`): `vello_hybrid` full redraw of Glyph is 3.4 ms CPU (3.0 strip
generation + 0.4 render call), 0.45 to 0.55 ms GPU; "The build time is
the same for 2223, 209 or 194 drawing calls, so it scales with the
outline geometry drawn. Every glyph instance is re-flattened every
frame." Compute Vello full redraw: 0.85 ms CPU (0.23 encode), 1.96 to
1.98 ms GPU. [R]

Tiger/Paris (not text) with `vello_cpu` 1 and 8 threads, hybrid,
compute Vello full and retransform vs Spinext: `spinext/reports/
vello-scenes.md:30-40` (1280 x 800: Paris full Spinext 63.3 ms vs
compute Vello 29.1, retransform 10.4; Tiger 2.70 vs 3.64/3.51; hybrid
3.79/58.7). No `cpu`/`simd` cells exist for Vello text scenes there. [R]

`cpu`, `simd` per scene for rasterize (all fills; us, `s4-timing.md:
528-540`): Glyph `metal` batched 1,437, `simd` 1,086, `cpu` 3,545; Line
2,519 / 2,690 / 17,222; Paragraph 3,668 / 3,348 / 18,865. Whole-surface
frame wall: Glyph `metal` 2,093 / 2,223 (T=8/16) vs `simd` 751 / 707,
`cpu` 20,103 / 19,504 (`:139-146`). Line whole: `metal` 2,869 / 2,518,
`simd` 889 / 849, `cpu` 25,063 (`:~162`). [R]

Important baseline caveat: the Vello baselines in the harness draw every
text instance as an ordinary path. Decision log: `vello_cpu` was "given
every instance as a plain path and no glyph cache" (`plan/decisions.md:
~305`). A grep of `spinext/` Rust and TOML finds no `glyph_run`,
`draw_glyphs`, `atlas_cache` or `glifo` use (only a comment in the
vendored resvg corpus, `spinext/corpus/resvg/crates/usvg/src/text/
cache.rs:260`). So the Vello figures above do not include Vello's glyph
run API or its atlas. [R]

### 1.3 Why Glyph is faster, according to the repo documents

- Prepare time, from the table above: Glyph prepare 0.46 ms vs 2.39 and
  2.52 (s4-metal-performance.md:346-350). The document attributes
  Line/Paragraph cost to flattening: "prepare (flattening on the CPU)
  is 2.39 and 2.52 ms" (`:361-366`). [R]
- Segments flattened per frame: Glyph 11,693 over 385 fills vs 73,709
  over 122 and 78,165 over 107 (`s4-timing.md:536-538`). [R]
- Reuse of rasters across instances: S2 `:~365`: "Per glyph, typing
  rasterizes nothing here; the inferred reason is that every typed
  glyph's raster is already held, so a glyph cache starting cold would
  rasterize each new glyph once. Per line, every keystroke
  re-rasterizes the line; per paragraph, the paragraph." Marked
  "inferred". [R]
- Fewer fills at Line/Paragraph, bigger each: "30 segments per fill"
  (Glyph) vs "600 to 731" (`s4-timing.md:546-548`); `metal` batched
  rasterize is 1.32 to 1.42x `simd` on Glyph (many tiny fills) and 0.94
  to 1.10x on Line/Paragraph. [R]
- Cost of the other side of the trade: Glyph has 10.72x the instances
  of Line, 1.05x the keys, 1.38x the edge keys (`s2-measurements.md:
  ~341`); Glyph scroll damage holds 1,841.9 instances vs 115.8 for
  Line. Glyph and Line renders differed on 2 to 8 pixels of 1,024,000
  by at most 7 levels because adjacent glyphs sharing a pixel blend
  separately (`:~367-374`). [R]
- Retained frames: Line and Paragraph are slightly cheaper than Glyph
  (0.98 vs 1.07 ms in place) since fewer instances to place. [R]
- design/012 prediction recorded on retained-path reuse: Line 1.05x CPU
  for 2.16x time (`design/012:611`). [R]

### 1.4 What the repo says about Vello text, caching and direction

- `research/subgraph-reuse.md:52-54`: "both Vello sparse-strips
  renderers already cache rasterized glyphs in an atlas, and text is the
  most common repeated geometry." (A repo statement, checked below:
  the atlas path exists in glifo at 9f56470 but is opt-in, 2.1.) [R]
- `research/renderer-damage-findings.md:134-165`: classic `vello` is a
  CPU-side retained encoding with `Scene::append(&other,
  Option<Affine>)` fragment reuse, nothing retained GPU-side across
  submissions; `vello_cpu` regenerates strips each frame; "the first
  cross-frame retained structure is glyph caching (atlas-based, via the
  new Glifo crate, per the Q1 2026 post)". Quotes the README listing
  glyph caching as open. [R]
- `research/gpu-2d-state-of-the-art.md:62`: classic Vello retains
  "nothing except the image atlas". `:132-137`: Slug "One quad per
  glyph. Curve and band data are retained; coverage is computed in the
  fragment shader." `:114-125`: Skia Graphite paths use MSAA or a cached
  path atlas. `:204`: piet-gpu paper-1 (dense text) 7.6 ms on Intel HD
  630 at 2048 x 1536. `:210`: "No source gives an Apple-silicon time for
  a text-heavy UI scene." [R]
- `research/mindbrix-rasterizer.md:56`: Mindbrix draws text from Core
  Text outlines shared per glyph, "There is no glyph raster atlas".
  `research/rive-renderer.md:125,157-165`: Rive retains no coverage or
  raster; every draw re-tessellates every frame; the doc's
  text-heavy-scene cost for 2,000 glyph instances is inference
  ("not measurement"). [R]
- `research/subgraph-reuse.md:120-131`: whole-pixel snapping keeps text
  crisp; cost is judder when moving 0.3 px per frame; options listed
  undecided (a few subpixel phases per raster; snap static text,
  re-rasterize animating content). [R]
- `plan/background.md:105-113,228-236`: Flatland composes image layers;
  Shapeland layers display vector Pictures; an unbroken run of picture
  layers "can always be flattened into a single image" and it "won't be
  built early". [R]
- `plan/decisions.md` D-5 / `plan/open-questions.md:67-69`: M1 originally
  planned vendored `vello_hybrid`; `vello_hybrid` is now `vello_gpu`.
  Roadmap line 54: waits on upstream PR #2162 (`RenderOptions::region`).
  `research/renderer-damage-findings.md:20,38`: hybrid is upstream's main
  GPU path; PR #1737 damage API; #1784/#1785 open. [R]

## Part 2. Vello, Masonry, Xilem

### 2.1 Vello at 9f56470 (all [V], paths relative to the checkout)

Classic `vello` (compute pipeline):
- `vello/src/scene.rs:455-458`: `Scene::draw_glyphs(&mut self, font)`
  returns a `DrawGlyphs` builder, with comment `// TODO: Integrate
  BumpEstimator with the glyph cache.` `scene.rs:624-666`
  (`draw`, `draw_outline_glyphs`): glyphs are not turned into paths
  here; they extend `resources.glyphs`, push a `GlyphRun` into
  `resources.glyph_runs`, and push a `Patch::GlyphRun`. Emoji/COLR/bitmap
  fonts take a per-glyph colour path (`:628-629`, `try_draw_colr`
  `:668+`).
- Outlines are resolved at render time in `vello_encoding/src/resolve.rs:
  428-490` (`Patch::GlyphRun`): hint handling (hint stays on only for a
  uniform scale, else off, `:435-452`), then
  `session.get_or_insert(glyph.id)` per glyph.
- The glyph cache is `vello_encoding/src/glyph_cache.rs`: it caches an
  `Arc<Encoding>` (the encoded outline as path tags and path data) per
  `GlyphKey` of font id, glyph id, font size bits, embolden, style bits,
  and `hint` (`:174-189` key; `:140-250` session). Position is NOT in the
  key: each glyph instance gets a transform (`resolve.rs:326-370`, the
  per-glyph `xform` with `translation: [glyph.x*scale, glyph.y*scale]`,
  y rounded when hinted `:349-351,361-363`). So positions are
  continuous (no phase buckets). Eviction `maintain()`
  (`glyph_cache.rs:~60-125`): entries unused for more than
  `MAX_ENTRY_AGE = 64` resolve phases are dropped; prune every 64 frames
  or when more than 256 cached; free list of 32 encodings. Hinting
  instances cached in `HintCache`.
- Every frame, per glyph instance, `resolve.rs:205-262` copies the
  cached encoding's `path_tags` (preceded by a `TRANSFORM` tag) and
  `path_data` into the scene data buffer, and a `PathTag::PATH` per run
  (`:218-225`); so the GPU pipeline sees every glyph instance as a path
  to flatten, bin and fine-rasterize each frame. The cache saves
  outline extraction and hinting, not rasterization. No raster, coverage
  or tile retention exists in the classic pipeline; `render_to_texture`
  (`vello/src/lib.rs:474-500`) calls `render_full` over the whole scene
  and `RenderParams` (`:357-369`) has base color, width, height and AA
  only: no region or damage field (grep for region/damage in
  `vello/src/lib.rs`, `render.rs` finds only image-dirty tracking at
  `lib.rs:541,548-554`). The `Renderer` keeps `image_atlas` (images
  only; `CHANGELOG.md:38`: image atlas residency preserved across
  renders).
- `Scene::append` (`scene.rs:~468-476`): "Appends a child scene. The
  given transform is applied to every transform in the child. This is an
  O(N) operation." It forwards to `Encoding::append`
  (`vello_encoding/src/encoding.rs:93-120`), which copies the other
  encoding's streams (including glyph runs) with the transform applied.
  So a fragment can be built once and re-appended under a new transform,
  at cost linear in its size, and the GPU still processes it in full.
- `doc/roadmap_2023.md:88-94` (glyph caching): "Most GPUs should be
  able to handle a UI scene with fully dynamically rendered text at full
  frame rate, but it is more efficient to cache the glyphs rather than
  re-rendering them each frame", especially for low-spec/high-dpi mobile
  GPUs and power; hinting on low-dpi displays "strengthens the case for
  caching the result of rendering"; plan: glyph caching and a texture
  atlas for rendered glyphs (issue vello#204). `:40`: "text is basically
  encoded as filled vector paths, but that doesn't scale to supporting
  glyph caching". `doc/vision.md:88-94` (piet-gpu vision): three glyph
  sources, platform bitmaps in an atlas (best hinting and RGB subpixel),
  dynamic vector rendering from outlines (best for large text,
  animation, zoom; lack of hinting and RGB subpixel "not a serious
  issue" on hi-dpi, text truncated in my reading, see file), and vector
  rendering through a glyph cache as a hybrid.

Sparse-strip renderers and `glifo`:
- A crate `glifo/` lives in the Vello repo ("Glifo provides APIs for
  efficiently rendering glyphs", `glifo/src/lib.rs:4-18`, "under rapid
  development. Consider it experimental for now"). Goals include "Cache
  those glyphs so that repeated renders of a glyph are fast".
- Atlas cache: `glifo/src/atlas/cache.rs` ("Glyph atlas cache with LRU
  eviction", `:4`). Key `GlyphCacheKey` (`atlas/key.rs`): font, glyph,
  size (exact f32 bits), hinting, and `subpixel_x` quantized to
  `SUBPIXEL_BUCKETS = 4` buckets (`key.rs:20-24`, quantize `:196-203`);
  only horizontal subpixel phases. Config defaults
  (`cache.rs:46-71`): `max_entry_age: 64`, `eviction_frequency: 64`,
  `max_cached_font_size: 128.0` ppem (above it, glyphs are "drawn
  directly each frame, since very large glyphs consume disproportionate
  atlas space"). Atlas pages default 4096 x 4096, up to 8 atlases,
  auto-grow (`sparse_strips/vello_common/src/multi_atlas.rs:711-720`);
  glyph padding 1 px (`cache.rs:36-47`); evicted regions are cleared via
  `PendingClearRect` (`:~75-95`). Hit/miss counters exist (`:~113-118`).
  In `glifo/src/glyph.rs:~380-392` the atlas is used only for solid
  paints and filled (not stroked) outlines, and only when
  `font_size <= max_cached_font_size`; COLR and bitmap glyphs cached
  separately.
- Opt-in: `vello_cpu`'s `glyph_run` builder sets `atlas_cache_enabled:
  false` (`sparse_strips/vello_cpu/src/render.rs:445-460`), the hybrid
  builder likewise (`sparse_strips/vello_hybrid/src/scene.rs:753-770`);
  callers enable it with `.atlas_cache(true)` (`vello_cpu/src/text.rs:
  252-255`). Both need the `text` Cargo feature (`vello_hybrid/Cargo.toml:
  59`, `vello_cpu/Cargo.toml:48`). Default glyph atlas 4096
  (`vello_cpu/src/render.rs:38`). Classic `vello` does not depend on
  glifo (no match in `vello/Cargo.toml`).
- A benchmark exists comparing cached/uncached, hinted/unhinted
  (`sparse_strips/vello_bench/src/glyph.rs:1-60`); no results are in the
  checkout.
- `vello_hybrid` damage support: `RenderRegion::Rects(&[RectU16])`
  (`sparse_strips/vello_hybrid/src/render/common.rs:72-92`): pixels
  outside are untouched, inside are byte-identical to a full render;
  clearing is separate. Scene recording is still per frame (repo's
  measurement: caller culling helps CPU, `gpu-2d-state-of-the-art.md:
  270-276`). `vello_cpu`: a TODO at `render.rs:92` about overwriting only
  the rendered region.

### 2.2 Masonry and Xilem (web)

Sources read (raw files on the `main` branch of github.com/linebender/
xilem, fetched 2026-12-21, no commit id was shown by the fetcher):
[W] `masonry_core/src/passes/paint.rs`, `masonry_core/src/passes/
compose.rs`, `masonry/src/widgets/portal.rs`, `masonry/src/widgets/
virtual_scroll.rs`, `masonry/src/widgets/label.rs`; docs.rs
`masonry_core` 0.5.0 `core::render_text` (source `core/text.rs`).
The summarizing fetcher paraphrased the files, so line-level details
are the fetcher's, not verified by me.

- Paint (paint.rs): `scene_cache: HashMap<WidgetId, (Scene, Scene,
  Scene)>` holds a pre-paint, paint and post-paint `Scene` per widget;
  a widget's `paint` etc. runs only when its `request_*paint` flag is
  set, after clearing that scene; flags reset after paint. Every frame
  the cached scenes of all non-stashed widgets are appended to
  `full_scene` with `Scene::append_transformed` using
  `content_box_to_layer_transform`; so cached fragments are re-appended
  every frame whether or not dirty. Each subwindow (layer) gets a fresh
  `Scene::new()` per frame, wrapped in `VisualLayer`/`VisualLayerKind::
  Scene`, returned as a `VisualLayerPlan`. A widget with a clip path
  gets `push_clip` (fill rect, non-zero). Code comment: "TODO - Handle
  damage regions." Nothing caches images or textures in this file.
- Compose (compose.rs): `compose_widget` recomputes `window_transform`
  and bounding box; calls `widget.compose` only when `request_compose`
  is set; and sets `state.needs_paint = true` (plus accessibility
  flags) on every widget it processes, but does not set
  `request_paint`. Consequence as reported: a transform-only change
  updates transforms and re-runs the append, not the widgets' paint
  callbacks (the second inferred from the two flags, not stated in a
  comment).
- Scrolling, Portal (portal.rs): `compose()` calls
  `ctx.set_child_scroll_translation(&mut child, -viewport_pos)`;
  position changes call `request_compose()`; `layout()` sets
  `ctx.set_clip_path(size.to_rect())`; `paint()` of the Portal is empty
  (only scrollbars request render). The file says nothing explicit
  about cached scenes or performance.
- Scrolling, VirtualScroll (virtual_scroll.rs): children are only the
  materialized range plus overscan, as `items: BTreeMap<usize,
  WidgetPod>`; off-range children are stashed; at the edge `layout`
  emits `VirtualScrollAction::Fetch`, the driver `add_child`/
  `remove_child`; ordinary scrolling uses `request_compose` and only
  requests relayout when the offset leaves the anchor item's extent;
  `compose` applies the offset as a scroll translation; `layout` rebuilds
  the extent model every pass; documented limitations include
  transformed children and focus (listed). Xilem/Masonry 0.5.0
  changelog: VirtualScroll moved onto `understory_virtual_list` (#1796);
  keyboard/accessibility scrolling for Portal and ScrollBar (#1596).
- Text: `Label::paint` calls `render_text(painter, Affine::IDENTITY,
  &layout.layout, &[brush], self.hint)`; `hint` defaults true and the
  doc says to disable it while an animation involving the label is
  ongoing; `Label` keeps up to 5 `TextLayout` entries
  (`CACHE_CAPACITY = 5`) with LRU eviction (layout cache, not glyph
  cache). `render_text` (docs.rs 0.5.0, `core/text.rs`): walks each line's
  `GlyphRun`s, strokes underline/strikethrough if styled, builds a
  `Glyph` list advanced by glyph advances and calls
  `painter.glyphs(font, brush).hint(hint).transform(..).glyph_transform
  (..).font_size(..).normalized_coords(..).draw(..)` (fill), and "does
  no caching" itself. Parley provides layout.
- Painter: the 0.5.0 changelog item "Painting moved from `vello::Scene`
  to the `imaging` crate's `Painter` (#1696)"; scene validation step
  added to the paint pass (#1894). Masonry's test harness moved to Vello
  CPU (#1739, #1839). Subwindows ("Layer" renamed, #1870) are
  UI-level overlays, not compositor layers (xilem-masonry-050 post).
- Release post "Xilem 0.5.0 and Masonry 0.5.0" (linebender.org/blog/
  xilem-masonry-050/, 2026-12-03): says nothing on damage, partial redraw,
  image or scene caching, or which Vello backend Masonry uses by default.
- Q1 2026 post (linebender.org/blog/tmil-25/, Raph Levien, 2026-04-19):
  glyph caching "first cut" exists but "more work is needed"; the crate
  formerly named parley_draw renamed Glifo and moved into the Vello repo
  "to make iterating on atlas-based glyph caching easier"; Masonry now
  uses `imaging` (xilem#1696) as its 2D abstraction, previously Vello
  Classic directly; Vello Hybrid "roughly beta quality" with "more
  performance work" needed; sparse strips 0.0.7 and Vello 0.8.0;
  linebender projects have used plain windows and swapchains and not
  exploited system compositors; `subduction` crate (Bruce Mitchener)
  started for compositor integration; Raph's own compositor blog post
  "in draft for over four years". Scrolling, damage not discussed. [W]
- Oct 2025 post (linebender.org/blog/tmil-21/, 2025-10-14, September
  update): Vello PR #1215 "Glyph Caches: Hinting Instances + Outline
  Paths"; vello_cpu described as very competitive. Nov 2025 post
  (tmil-22, 2025-11-13): Parley performance work on larger paragraphs;
  hybrid multiple image atlases (vello#1252). Neither covers Masonry
  paint, scrolling or damage. [W]
- "Advice for the next 100 Rust GUIs" (linebender.org/blog/
  next-100-guis/, Raph Levien, 2026-11-21): says using the system
  compositor is "increasingly important", suggests a high-level layer
  interface like CALayer with polyfills; layers can cut re-rendering of
  unchanged parts but cost RAM, and "using too many layers can actually
  slow things down" (heuristics or hints such as SwiftUI `drawingGroup`
  and Flutter `RepaintBoundary`); criticizes immediate mode for
  redrawing everything; text layout "basically solved" with Parley and
  layout caching called necessary; no discussion of glyph caching or
  atlases; web lacks virtualized lists. [W]
- Other: Linebender blog 2026-11-07 "JIT bitmap text rendering for
  microcontrollers" (Raph Levien): bitmap fonts on RP2350, per-string
  JIT, unrelated to GPU atlases; mentions rejecting caching JIT output
  for RAM. [W] (Low relevance.)
- Search-only [S]: RustWeek 2025 slides by Raph Levien (Google Slides,
  `docs.google.com/presentation/d/1f_vKBJMaD68ifBO2j83lBly9Zdk-
  2bsvj_DIHXxvcuk/htmlpresent`) said to describe a shift toward caching
  paths, "path caching generalizes glyph caching"; not opened.

## Part 3. How others do text and scrolling

### 3.1 Text: atlas of rendered bitmaps

- Skia (Ganesh and Graphite): sub-run types `kDirectMaskStreamTag`,
  `kSDFTStreamTag`, `kTransformMaskStreamTag`, `kPathStreamTag`,
  `kDrawableStreamTag`; order in `MakeInAlloc` is SDF (when enabled and
  `isSDFT`), then direct mask, then drawable, path, then a
  transformed-mask "last resort"; atlas used only when the device text
  size is below `maxMaskSize` (256 when SDF is compiled out); last-resort
  max glyph dimension 254 px. [W]
  https://skia.googlesource.com/skia/+/HEAD/src/text/gpu/SubRunContainer.cpp
  (undated, HEAD).
  Graphite comment: the largest SDF glyph can be 170 x 170 with padding,
  "3 in a 512x256 plot, or 9 in a 512x512 plot". [S]
  https://skia.googlesource.com/skia/+/HEAD/src/gpu/graphite/text/TextAtlasManager.cpp
  Skia's direct-mask path reuses an existing glyph raster when the 2x2
  matrices match and the translation difference is integer. [S, same
  search]. Skia's per-glyph subpixel bucket count not confirmed.
- WebRender: glyphs rasterized on a thread pool during scene building
  and put in a texture atlas before frame render ("GPU text rendering
  assumes glyphs are already in that atlas"); eviction not described.
  [W] https://source.firefox.dev/docs/gfx/RenderingOverview.html
  Mozilla bug 1628965: very large font sizes look blurry because glyph
  sizes are capped to fit the atlas, blocked on path rendering support.
  [S] https://bugzilla.mozilla.org/show_bug.cgi?id=1628965
- Flutter Impeller: glyph atlas, A8 single-channel backing, separate
  color-bitmap atlas for emoji, rectangle packer with 2 px padding,
  atlas size chosen by trying larger sizes until all glyph pairs fit,
  per-(font, scale) glyph position map, 4 subpixel X positions to match
  Skia, sampler linear when the transform is translation and scale only,
  large glyph sizes clamped. [S] (engine sources listed in the search:
  https://flutter.googlesource.com/mirrors/engine/+/HEAD/impeller/
  entity/contents/text_contents.cc and
  https://flutter.googlesource.com/mirrors/engine/+/refs/heads/main/
  impeller/typographer/glyph_atlas.cc). Issue
  https://github.com/flutter/flutter/issues/112213 says Impeller text
  "only uses glyph atlases with glyphs in them rendered at-scale". [S]
- DirectWrite/Direct2D: documents glyph runs, ClearType and subpixel
  positioning ("Glyphs may begin on any sub-pixel boundary"); layout
  caches glyph positions. Internal GPU glyph cache not documented in
  what was found. [S]
  https://learn.microsoft.com/en-us/windows/win32/directwrite/introducing-directwrite
- Core Text / Core Animation glyph caching: not found (see 3.6).
- Glifo/Vello: Part 2.1 (4 horizontal subpixel buckets, LRU, 4096 pages).
- Coherent Prysm docs (a UI middleware): very large text uses
  path-tessellated glyphs that "are currently not cached". [S]
  https://docs.coherent-labs.com/cpp-prysm/integration/optional_features/textrendering/

### 3.2 Text: drawn from outlines on the GPU each frame

- Slug (Eric Lengyel): "A Decade of Slug", 2026-03-17: renders from
  Bezier data, no precomputed or cached image textures; band data
  texture halved to two 16-bit components; per-glyph quads; patent
  dedicated to the public domain, reference shaders MIT on GitHub; goal
  stated as rendering a reasonable amount of text on 2016 consoles
  without significantly affecting frame rate; no numbers, nothing on
  hinting or subpixel positioning. [W]
  https://terathon.com/blog/decade-slug.html . A WebGPU/Rust article
  claims higher GPU cost than other algorithms but "a fraction of a
  fraction" of the budget, with no measurements. [S]
  https://gabdube.github.io/articles/rust_slug/rust_slug.html
  Slug repository README: band counts chosen to minimize the maximum
  curves per band. [S]
  https://raw.githubusercontent.com/EricLengyel/Slug/main/README.md
- Pathfinder: README claims often matching or beating the best CPU
  rasterizers at small sizes and "multi-factor speedups" at large; lists
  slight hinting, LCD subpixel AA, stem darkening; no figures; not
  stated whether text is atlas or outline. [W]
  https://github.com/servo/pathfinder
- Rive Renderer and Skia Graphite path choices: see Part 1.4 (repo notes)
  and Skia in 3.1; Graphite's own choices were not read from primary
  pages beyond the sub-run code. Vello classic: Part 2.1.
- Published glyph throughput numbers (glyphs per ms) for any of these:
  none found (see "Not found").

### 3.3 Quality notes found

- Vello roadmap: hinting on low-dpi gives quality that "strengthens the
  case for caching the result of rendering" (`doc/roadmap_2023.md:90`
  at 9f56470). Vello vision: dynamic vector rendering lacks hinting and
  RGB subpixel but is best for large text, animation, zoom
  (`doc/vision.md:88-94` at 9f56470).
- Vello classic hints only when the transform is a uniform scale
  (`vello_encoding/src/resolve.rs:435-452`). Masonry `Label` doc: disable
  hinting during animation to avoid shimmering (label.rs, [W]).
- Skia/Impeller 4 horizontal subpixel positions; DirectWrite subpixel
  ClearType (above). Patents (US 11568836, 11120774) describe storing
  several subpixel-offset versions per glyph in an atlas; not Microsoft's
  confirmed implementation. [S]
- Cache memory/size figures found: Mapbox 1024 x 1024 glyph texture fits
  about 900 CJK glyphs (issue from 2016) [S]
  https://github.com/mapbox/mapbox-gl-test-suite/issues/126 ; glifo
  4096 x 4096 pages x 8 (Part 2.1); Skia SDF plot sizes above.

### 3.4 CJK and large glyph sets

- Atlas policies in open source libraries, no CJK-specific analysis:
  beamterm (fixed pool with LRU, double-width CJK take two slots, 192
  layers x 32 glyphs = 6,144 slots); slate-text clears all entries when
  the cap is exceeded ("glyphs are cheap to re-rasterize relative to
  stalling GPU frames"); glyphon refuses to evict glyphs in use this
  frame, returns "full" if all are in use. [S]
  (docs.rs pages listed in the search: beamterm-core, slate-text,
  glyphon `text_atlas.rs`.)
- Plasma issue suggests SDF so one texture serves any size and leaves
  room for more CJK characters. [S] https://github.com/H-uru/Plasma/issues/1490
- Counts: Wikipedia "Chinese character frequency": about 590 / 940 /
  2,400 most frequent characters cover 80% / 90% / 99% of text; level-1
  of the GB 2312-type list covers 97.97%, level 2 adds 1.51%. [S]
  https://en.wikipedia.org/wiki/Chinese_character_frequency
  Noto Sans CJK v1.004 JP/KR/SC/TC: 44,683 distinct glyphs in 65,535
  slots (Wikipedia Noto fonts table). [S]
  https://en.wikipedia.org/wiki/Noto_fonts . The Japanese jōyō count
  (2,136) was not verified by search.
- Outline complexity: FreeType mailing list reply says CJK ideographs
  need more Bezier control points and drawing operators than Latin
  [S, lists.gnu.org/archive/html/freetype/2010-09/msg00010.html, a forum
  reply, not a measurement]; a 2026 arXiv paper on Chinese vector fonts
  attributes density to multiple components, nested contours and
  dense local detail [S, arXiv 2607.17251]. No segments-per-glyph
  numbers found. W3C WebFonts WG message (2019-02) says Google's
  measurements suggest most pages use mostly common characters plus a
  few rare ones; the numbers are in images. [W]
  https://lists.w3.org/Archives/Public/public-webfonts-wg/2019Feb/0016.html
- Whether anyone renders CJK from outlines because of atlas pressure:
  no source found.

### 3.5 Scrolling by composing cached content, and edges

- Chrome `cc`: scroll and pinch handled on the compositor thread so they
  need not wait for Blink; content split into tiles per raster scale
  (about 256 px for software raster, about viewport width by a quarter
  viewport height for GPU raster); `TileManager` prioritizes tiles for
  the active and pending trees, then those near the viewport; heuristics
  for changing raster scale matter during zoom and are "delicate"
  (warning in the doc); pending tree is staged until rasterized while the
  active tree keeps scrolling. [W]
  https://chromium.googlesource.com/chromium/src/+/main/docs/how_cc_works.md
  (undated, `main`). Missing tiles: Chromium draws the frame without
  missing tiles rather than blocking, tracking checkerboarded frames
  [S] https://grida.co/docs/wg/research/chromium/interaction-and-quality ;
  impl-side painting design doc names "newly exposed tiles" and
  checkerboarding [S]
  https://www.chromium.org/developers/design-documents/impl-side-painting/
- WebRender: picture caching, "slices" made of tile caches; tiles track
  their contents and redraw only invalidated ones; invalidated tiles
  split like a quad tree and merge back; interned IDs make invalidation
  a list compare; scrolling frames in a spatial tree; the scene holds
  content past the viewport; APZ can shift a layer offset and recomposite
  without rerunning the pipeline. [W]
  https://source.firefox.dev/docs/gfx/RenderingOverview.html . Bugs: picture caching enabled
  in Firefox 66 (bug 1518405), multiple scroll roots in Firefox 69
  (1558106), tiles evicted too eagerly (1627588, fixed Firefox 77),
  excess invalidation from an unsnapped scroll offset (1620014); caching
  constantly changing tiles is redundant work (1518407). [S]
  https://bugzilla.mozilla.org/show_bug.cgi?id=1494775 (meta bug).
- Flutter: `RepaintBoundary` gives a child its own display list and
  layer, so a scrolling ancestor does not force repaint of unchanged
  content; the engine may rasterize and cache a static complex subtree
  as pixels at a one-time cost; not guaranteed; place boundaries
  strategically. [W]
  https://api.flutter.dev/flutter/widgets/RepaintBoundary-class.html
- Core Animation: a layer caches the content its client draws in a
  bitmap (backing store); animation "avoids this expense by whenever
  possible ... manipulating the cached bitmap in hardware"; a render
  server composites layers. [S] Apple archive guide:
  https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/CoreAnimation_guide/ImprovingAnimationPerformance/ImprovingAnimationPerformance.html
  (archived, older). Scroll-specific behavior (CAScrollLayer or
  UIScrollView tiling) not found.
- Android HWUI: UI thread records display lists (RecordingCanvas),
  RenderThread replays them; changing only a property such as
  translation can reuse the display list; hardware layers update only
  when dirty (AOSP source comments). [S]
  https://xckevin.github.io/en/blog/android-renderthread-hwui/ (a
  blog); AOSP `RenderNode.cpp` listings. Whether a scrolled list is
  re-rasterized each frame was not established.
- Re-render every frame: Rive (no damage tracking, no retained coverage,
  `research/rive-renderer.md:125-126` [R]); Masonry/classic Vello (2.1,
  2.2); Vello hybrid/cpu regenerate strips per frame (2.1). Raph's
  stated reason against immediate-mode re-rendering is that it redraws
  everything instead of using compositor layers (next-100-guis, [W]).
- Flatland: described in this repository: layers composite image content
  (`plan/background.md:105-113` [R]). Fuchsia source not read (rules).
- Edge behavior and zoom: Chrome tiles at raster scale with heuristics
  on zoom; WebRender holds content past the viewport and evicts; Masonry
  VirtualScroll creates/removes child widgets at the edge via Fetch
  actions (above). Core Animation, Flutter and Android edge behavior:
  not found.

### 3.6 Not found / uncertain

- Vello glyphs/ms or any Apple-silicon text-heavy UI benchmark; the
  glifo `vello_bench` results are not in the checkout; Linebender posts
  read give no figures. The repo itself says "No source gives an
  Apple-silicon time for a text-heavy UI scene"
  (`research/gpu-2d-state-of-the-art.md:210`).
- How Masonry actually drives frames at the top level (which Vello
  backend by default after the `imaging` move, whether the full scene
  is re-rendered every frame): inferred from the paint pass only. The
  fetcher saw no damage-region code ("TODO - Handle damage regions").
  The Zulip threads, Xilem issues and PRs on this were not found by
  search; no public discussion of retained rasters or a compositor for
  Masonry was found beyond the Q1 2026 and next-100-guis posts.
- Whether `imaging` or Masonry enable glifo's atlas cache: not found.
  At 9f56470 the glyph-run builders in `vello_cpu` and `vello_hybrid`
  default it off.
- Current state of glifo upstream after 2026-08-01: only the Q1 2026
  post (April) and the 9f56470 sources; nothing dated later about the
  atlas was found. Vello PR descriptions for the atlas (cache hit
  rates, speedups) not found.
- Skia's quarter-pixel bucket count and its CPU atlas dimensions;
  Graphite's text decisions beyond the SubRun order; WebRender subpixel
  buckets; DirectWrite/Direct2D GPU glyph cache; Core Text and Core
  Animation glyph caching; Impeller atlas dimensions; all not read from
  primary sources.
- Published segments-per-glyph for CJK against Latin; the typical count
  of distinct CJK glyphs on a page beyond Wikipedia coverage figures;
  any account of a renderer choosing outlines because of CJK atlas
  pressure.
- Checkerboard behavior when scroll outpaces raster in current Chrome
  beyond the two search-level sources; Android scroll handling;
  Flutter's behavior on zoom.
- Distinct glyph count of the Glyph scene (only 385 total fills and the
  69-character set are in the repo files read); the pixel size list of
  every text style; whether the S4 figures with real Noto fonts exist
  (they use synthetic glyphs).
- In this repo, no measured paced move/scroll frame figure with Vello as
  baseline; the Vello comparison table covers full-redraw and retained
  frames only. No `cpu`/`simd` comparison with Vello on text is in
  `vello-scenes.md`.
