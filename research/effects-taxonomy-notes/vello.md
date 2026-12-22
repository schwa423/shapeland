# Effects taxonomy notes: `vello`

Gatherer notes for [the charter](../effects-taxonomy.md), area `vello`.
Gathered 2026-12-22. Facts carry sources; "(memory)" marks anything not
checked against a source in this run.

## Sources and revisions

- **Local pin.** `~/.cargo/git/checkouts/vello-348d5f1672e79ca5/9f56470`
  (`9f56470c01302ce90d8a1392cf609c2f8b65442c`, committed 2026-08-13,
  "sparse_strips: Rectangle clips: integer fast path and push_clip_rect";
  per GitHub's commit API, and per `research/renderer-damage-findings.md` it
  is the head of the old #1786 branch, not a `main` commit). Workspace
  `vello` 0.9.0 + Unreleased, `vello_common`/`vello_cpu`/`vello_hybrid`
  0.2.0, `sparse_strips/` layout (`Cargo.lock` lines 2841-2931). Below,
  `PIN/` stands for that directory.
- **Upstream `main`** at `b14c41d4` (2026-12-21), read through
  raw.githubusercontent.com and the GitHub REST API: `README.md`,
  `vello_gpu/src/lib.rs`, `vello_cpu/src/lib.rs`,
  `vello_common/src/filter_effects.rs`, `vello_common/src/record.rs`, and
  the changelogs `vello_cpu/CHANGELOG.md`, `vello_gpu/CHANGELOG.md`,
  `research/CHANGELOG.md`. Cited as `UP/<path>`.
- Issues and PRs on github.com/linebender/vello, cited `#N` =
  `https://github.com/linebender/vello/issues/N` (PRs resolve from the same
  URL). Dates are created / closed or merged.
- Linebender blog: [2026 Q1 update](https://linebender.org/blog/tmil-25/)
  (2026-04-19); [Advice for the next 100 Rust GUIs](https://linebender.org/blog/next-100-guis/)
  (2026-11-21). No later "This Month in Linebender" exists
  ([atom feed](https://linebender.org/atom.xml), checked 2026-12-22).

**Three renderers, renamed since the pin.** Upstream now presents `vello_cpu`
(most mature), `vello_gpu` (formerly `vello_hybrid`; CPU sparse-strip
generation, GPU raster and compositing through ordinary render passes,
wgpu and WebGL2; "intended to become the primary renderer for production
GPU use") and the original compute renderer, now `research/vello_research`
and described as experimental (`UP/README.md`; reorganization #1871,
2026-09-02 to 2026-09-14). Below, "classic" = the compute renderer, "CPU"
= `vello_cpu`, "GPU" = `vello_gpu`/`vello_hybrid`, "sparse" = both of the
latter, which share `vello_common`.

## 1. Effect support by renderer (state at upstream `main`, 2026-12-21)

✓ supported, ~ partial or with caveats, ✗ absent, P = panics if used.

| Effect | classic | CPU | GPU | Notes / source |
|---|---|---|---|---|
| Solid brush | ✓ | ✓ | ✓ | |
| Linear / radial (incl. two-point conical, focal) / sweep gradients | ✓ | ✓ | ✓ | classic `PIN/vello_shaders/shader/fine.wgsl:1225-1313` (CMD_LIN_GRAD, CMD_RAD_GRAD with strip/circular/focal kinds, CMD_SWEEP_GRAD); sparse `PIN/sparse_strips/vello_common/src/encode.rs:108-183`. GPU can compile sweep out (`gradient_sweep` feature, #1978, `UP/vello_gpu/CHANGELOG.md` 0.4.0) |
| Extend modes pad / repeat / reflect | ✓ | ✓ | ✓ | `fine.wgsl:864-892`; peniko `Extend` |
| Gradient interpolation colour space | ✗ sRGB only | ✓ | ✓ | classic ramp builds in sRGB regardless of `interpolation_cs`, honours only premul vs unpremul alpha (`PIN/vello_encoding/src/ramp_cache.rs:119-150`; unpremul added #1268); sparse honour `interpolation_cs` and hue direction (`PIN/.../vello_common/src/encode.rs:335-420`) |
| Images, quality low/medium/high | ✓ nearest/bilinear/bicubic | ✓ | ✓ external textures; pixmaps via glyph atlas | bicubic since vello 0.9.0 (#1557); classic `fine.wgsl:1315-1380`. GPU dropped its image atlas: images are bound as caller-owned external textures (#1824, #2061), `wgpu::ExternalTexture` for YCbCr video (#1995); unreleased: pixmap images uploaded per scene again (`UP/vello_gpu/CHANGELOG.md` Unreleased) |
| Image tint | ✗ | ✓ | ✓ | `set_tint` (`PIN/.../vello_cpu/src/render.rs:611`) |
| Blend modes (all 16 separable + non-separable Mix, 14 Porter-Duff Compose incl. PlusLighter) | ✓ in layers | ✓ | ~ | GPU shader covers all (`PIN/.../vello_sparse_shaders/shaders/blend.wesl:178-420`), but destructive compose modes (Clear, Copy, SrcIn, DestIn, SrcOut, DestAtop: peniko `blend.rs:179-189`) panic when non-isolated (`PIN/.../vello_hybrid/src/scene.rs:883-891`; "certain blend modes for non-isolated blending ... will panic", `UP/vello_gpu/src/lib.rs:77-78`) |
| Non-isolated blend per draw | ✗ (layers only) | ✓ | ~ | CPU `set_blend_mode` (#1159, cpu 0.0.5); root blends isolated from target since #1865 |
| Group opacity | ✓ `push_layer(alpha)` | ✓ | ✓ | classic `PIN/vello/src/scene.rs:105-120` |
| Clip layers (isolated) | ✓ fill or stroke clip shape | ✓ | ✓ | classic `scene.rs:192-199`, stroked and even-odd clip shapes since 0.7.0 (#1332, #1342). Classic caveat: blends inside a clip layer wrong (#1198, `scene.rs:176-181`) |
| Non-isolated clips | ✗ | ✓ | ✓ | `push_clip_path`/`push_clip_rect` (#1916), cull flattening outside clip (#1954); now constrain the visible area of a layer, not each path (#2113, Unreleased) |
| Luminance mask from scene content | ✓ `push_luminance_mask_layer` | ✗ | ✗ | classic computes it in fine at END_CLIP (`fine.wgsl:1160-1164`; #1183, 0.6.0). Caveat on targets that ignore alpha (`scene.rs:139-149`) |
| Alpha / luminance mask from a caller pixmap | ✗ | ✓ | P | CPU `Mask::new_alpha` / `new_luminance` from a `Pixmap` (`PIN/.../vello_common/src/mask.rs:4-30`), per draw or per layer; offset masks #2068. GPU: "Masks are not yet supported", draws and layers with a mask panic (`UP/vello_gpu/src/lib.rs:77`; #2121) |
| Blurred rounded rect (analytic Gaussian, one radius) | ✓ | ✓ | ✓ | single paint, no offscreen: classic `CMD_BLUR_RECT` in fine using an erf approximation (`fine.wgsl:715, 1173-1224`; #665, 2024-08); sparse as an encoded paint over the inflated rect (`PIN/.../vello_cpu/src/render.rs:394-441`); GPU fast path #1610 (2026-05). Inverse variant for inset shadows (#1715, #1718, 2026-06 to 2026-11). Sparse painted std_dev/√2 too narrow until #2062 (merged 2026-12-11). Per-corner / elliptical radii not supported (#1245, open) |
| General Gaussian blur on a layer | ✗ | ✓ single-thread | ✓ | `push_layer(..., filter)`; maintainers say no plans for classic (nicoburns on #1706, 2026-06-12). Anisotropic σ (#1997, 2026-11-01) |
| Drop shadow, drop-shadow-only, offset, flood | ✗ | ✓ | ✓ | `UP/vello_common/src/filter_effects.rs:12-29` |
| Filter chains | ✗ | ✓ linear only | ✓ linear only | #2091 / #2092 merged 2026-11-20 / 11-23; branching graphs and `FilterInputs` not implemented (same file) |
| Colour matrix, component transfer, CSS brightness/contrast/grayscale/hue-rotate/invert/saturate/sepia | ✗ | ✗ (P) | ✗ (P) | `ColorMatrix` in open PR #1765 (2026-07-24, updated 2026-12-12; re-implements #1623), with a variable-stride filter record #2161 (open); CSS functions lower to it (#1695 task list) |
| Morphology, convolve, turbulence, displacement, lighting, tile, image, composite, blend primitives | ✗ | ✗ (P) | ✗ (P) | enumerated but unimplemented (`UP/vello_common/src/filter_effects.rs:31-49`; tracking #1296, open) |
| Backdrop filters / BackgroundImage input | ✗ | ✗ | ✗ | `FilterSource::BackgroundImage`/`BackgroundAlpha` enumerated (`PIN/.../vello_common/src/filter_effects.rs:739-768`), nothing implements them; "Backdrop filters" unchecked in the Blitz tracking issue #1491 (open, 2026-03-05) |
| Filters in CPU multithreaded mode | - | P / ignored | - | "even simple filters are currently unsupported" (`UP/vello_cpu/src/lib.rs` Current state); ignore-not-panic work #1702, #1696 closed unmerged |
| Strokes | ✓ GPU-side | ✓ CPU-side | ✓ CPU-side | classic expands strokes in the flatten shader (`PIN/vello/src/scene.rs:369-394`, `GPU_STROKES = true`); sparse expand with `kurbo::stroke_with` on the CPU before flattening (`PIN/.../vello_common/src/flatten.rs:221-257`) |
| Dashing | ✓ CPU | ✓ CPU | ✓ CPU | classic: "We currently don't support dashing on the GPU", dashes via `kurbo::dash` then encoded (`scene.rs:411-439`); sparse inside kurbo stroking |
| Glyphs | ✓ outlines as paths | ✓ outlines to strips; experimental atlas | same as CPU | see Retention. Hinting, COLR (with blend modes, #1584), bitmap glyphs, VARC (#1594), synthetic embolden (#1628), text decorations with skip-ink (#1592) |
| Aliased rendering | ✗ | ✓ | ✓ | `aliasing_threshold` per draw or clip (#2121) |
| Colour spaces of rendering / blending | sRGB-encoded, 8-bit | sRGB, u8 or f32 pipeline | sRGB | No linear-light blending option or wide-gamut target was found in either source (see Looked for and not found). CPU has u8 ("OptimizeSpeed") and f32 ("OptimizeQuality") pipelines (`PIN/.../vello_cpu/src/lib.rs:72-79`) |
| Dithering | ✗ | ✗ | ✗ | no `dither` in any source file of the pin |

## 2. How each is implemented

**Classic (compute).** One sequence of compute stages per frame over the
whole encoded scene (path flatten, binning, coarse, fine). Everything
above is a per-tile command in the fine shader's command list (PTCL):
gradients, images, blurred rect and blends are evaluated per pixel in fine
(`fine.wgsl:1083-1395`). Layers are not textures. BEGIN_CLIP pushes the
tile's current colour onto a per-thread blend stack, END_CLIP composites
with blend, alpha or luminance (`fine.wgsl:1120-1169`). The stack holds 4
levels in registers and spills deeper levels to a `blend_spill` buffer
sized in coarse (`PIN/vello_shaders/shader/shared/config.wgsl:56-59`,
`coarse.wgsl:462-463`; more than four levels deep since 0.3.0, #657). So
group opacity, blends, clips and luminance masks cost no offscreen
surface, but neighbourhood effects cannot be expressed: a tile's fine
pass sees only its own pixels. The blur tracking issue #476
(2024-02-29, open) says filters need intermediate textures, "non-trivial
changes to the rendering model". The render-graph design PR #784
(2025-01-08, still open, last touched 2026-10-30) proposed "Gallery" and
"Painting" objects producing textures that can be drawn back. It was never
merged, and maintainers said in June 2026 there are no plans for filters in
classic (#1706).

**Sparse strips, shared front end.** Paths are flattened and turned into
sparse strips (coverage runs) on the CPU. Stroking and dashing are CPU
geometry. Every frame records into a scene-graph-like IR. Its module doc
says (`UP/vello_common/src/record.rs:1-30`, same text at the pin):
- CPU inlines ordinary layers (blend, opacity, mask, clip) into the
  parent's command stream, so their content goes into blend buffers during
  fine rasterization (`PIN/.../vello_cpu/src/fine/mod.rs:428-499`). Only
  filter layers are rendered to a separate pixmap, because spatial filters
  sample neighbouring pixels.
- GPU "needs to render *every* layer separately": each layer goes to an
  intermediate texture.
- Filter layers may be larger than the viewport: content that would
  otherwise be culled must still be rasterized for a large blur.
  `Filter::filter_expansion` and `source_expansion` give the output
  and input growth separately (drop shadows grow one way and need source
  from the other; `PIN/.../vello_common/src/filter_effects.rs:103-140`).
  Content is shifted so negative coordinates are never needed
  (`PIN/.../vello_cpu/src/render.rs:494-506`). Filter layers are clipped to
  the viewport (#2094, 2026-11-23).

**GPU scheduler and filter passes.** The GPU rewrite (#1759, merged
2026-07-24) removed coarse rasterization. A scheduler walks the layer
tree bottom-up and ping-pongs between "even" and "odd" intermediate
texture pages (atlases) by depth. It allocates lazily, and at most the
maximum layer depth's worth of pages is live. It batches independent
layers into the same render-pass "round" but never allocates extra pages
to improve batching (`PIN/.../vello_hybrid/src/schedule/mod.rs:1-90`).
Filters run as separate passes over the layer's atlas region: copy,
flood, offset, downscale, horizontal blur, vertical blur
(`PIN/.../vello_hybrid/src/filter.rs:72-80`). Blur is multi-scale: 2×
decimation until the remaining σ ≤ 2, then a separable kernel of at most
13 taps, then upsample (`PIN/.../vello_common/src/filter/gaussian_blur.rs:35-75`).
Atlas regions are padded by half the kernel so shaders can assume
transparent borders (`filter.rs:20-28`). Blur σ follows the layer's
transform: its scale is extracted, and an anisotropic σ is supported since
#1997. Skew and rotation are not handled specially (`gaussian_blur.rs:15-33`, pin
version averaged x/y scale). CPU runs the same filter set on the layer
pixmap with u8 and f32 variants (`PIN/.../vello_cpu/src/filter/mod.rs:1-60`).

**Blurred rounded rect** is an analytic paint (erf-based) in all three: a
single pass, no offscreen, bounds inflated by the kernel extent (2.5σ at
the pin, 3σ after #2062).

**API shape.** Classic: immutable-ish `Scene` built by `push_layer(clip
style, blend, alpha, transform, clip shape)` / `pop_layer`. Transforms are
not part of the layer stack (`PIN/vello/src/scene.rs:85-120`). Sparse at the
pin: stateful `RenderContext`/`Scene` (`set_paint`, `set_transform`,
`set_blend_mode`, `set_filter_effect`, `push_layer(clip, blend, opacity,
mask, filter)`) (`PIN/.../vello_cpu/src/render.rs:471-560`). Upstream
(#2121, Unreleased) removed drawing state: `fill(FillDraw)`,
`stroke(StrokeDraw)`, `push_clip(Clip, transform)`, `push_layer(Layer)`,
and `set_filter_effect` is gone (`UP/vello_cpu/CHANGELOG.md` and
`UP/vello_gpu/CHANGELOG.md` Unreleased). So an effect is always "a layer with
optional clip + blend + opacity + mask + filter", one filter (linear
chain) per layer.

## 3. Roadmap, open work, maintainers' statements

- **Filters.** #476 (classic tracking, open since 2024-02); #1296 (sparse
  remaining primitives, open, updated 2026-12-02); #1695 (CSS `filter()`
  set, open: blur ✓, drop shadow ✓, linear chains landed in #2091/#2092,
  colour matrix pending #1765). Changelog history: CPU filters
  experimental from 0.0.5 (2026-01-08, #1286); GPU filters from 0.0.7
  (2026-03-24, #1494); linear chains 0.5.0 (2026-12-07).
- **Backdrop filters, masks on GPU, retained sub-renders**: listed as open
  in the Blitz tracking issue #1491 (nicoburns, 2026-03-05). It also asks
  for "Render Scene to retained texture / atlas slot (= mini render
  graph?)", to render sub-images with the main renderer and keep them
  across frames, for CSS `mask`. Still unchecked as of 2026-12-22. No PR
  implementing backdrop reads or retained layer textures was found.
- **Damage / partial rendering.** #2162 "vello_gpu: Add
  RenderOptions::region" is open (2026-12-11, updated 12-12). It confines
  pixels only and saves no scene preparation (unchanged since
  `research/renderer-damage-findings.md` update of 2026-12-12).
- **Raph Levien, 2026-11-21** ([next-100-guis](https://linebender.org/blog/next-100-guis/)):
  toolkits should use the system compositor's layers where possible, with
  GPU fallbacks; layers cost RAM and need heuristics or hints. He criticizes
  immediate mode for re-rendering everything and wants caching of costly
  intermediates (text layout). This is about toolkits, not a Vello renderer
  plan.
- **Q1 2026 update** (2026-04-19): hybrid "roughly beta"; the unified
  "Vello API" abstraction over CPU and hybrid was abandoned as more
  complex than expected (consumers use AnyRender or imaging instead);
  glyph atlas caching is a "first cut".

## Retention (frame to frame)

| What | Renderer | Kept across frames? | Keyed / invalidated by | Source |
|---|---|---|---|---|
| Scene encoding / recording | all | No. Classic `Scene` can be kept and `append`ed with a transform (O(N) copy), but is re-processed in full each render. Sparse re-record every frame | - | `PIN/vello/src/scene.rs:460-469`; `record.rs` doc |
| Cached sparse strips of a path (replay) | sparse | **Added then removed.** #1137 (merged 2025-08-13) added `Recording` with `CachedStrips`: record once, replay with cached strip geometry, alpha indices patched; integer translation left to follow-ups. #1611 (2026-04-29 to 05-04, LaurenzV) removed recordings from both sparse renderers. The changelog cites "a number of downsides"; reasons are in a Zulip thread not readable here | `UP/vello_cpu/CHANGELOG.md` 0.0.8 Removed; #1137; #1611 |
| Glyph outlines (as path encodings) + hinting instances | classic | Yes | font id, index, size, coords, embolden, hint, style; pruned after 64 unused resolves, forced prune past 256 entries | `PIN/vello_encoding/src/glyph_cache.rs:17-26, 94-130` |
| Glyph bitmap atlas | sparse (glifo) | Yes, **experimental, off by default** (CPU passes `atlas_cache_enabled: false`) | glyph key incl. size, variation coords; age-based eviction; size cap (large ppem drawn directly each frame) | `PIN/glifo/src/atlas/mod.rs`, `atlas/cache.rs`; `PIN/.../vello_cpu/src/render.rs:445-460`; open #1788 (frame-aligned aging), #2157 (evict when full) |
| Hinting instance cache | sparse | Yes, configurable size | - | #2102 (2026-11-24) |
| Gradient ramps (LUTs) | classic, GPU | Yes, LRU | stops + alpha interpolation space (+ colour space in sparse); classic retains 64 ramps of 512 samples | `PIN/vello_encoding/src/ramp_cache.rs:12-110`; `PIN/.../vello_hybrid/src/gradient_cache.rs`; key fix #1932 |
| Image atlas residency | classic | Yes since 0.9.0 (#1558) | image id; override textures marked dirty (#1638) | `PIN/vello/src/render.rs:140-195` |
| Images | GPU | Caller-owned external textures bound per render; bind groups kept across renders in open #2163 | caller | #1824, #2061, #2163 |
| Intermediate layer/filter textures | GPU | Allocations (pages) persist and grow; **contents do not**. Filter regions deallocated at end of each frame (#1734); `reset_and_shrink` frees what earlier scenes grew (#2078) | - | `UP/vello_gpu/CHANGELOG.md` 0.1.0, 0.4.0 |
| Blurred results, layer contents, filter outputs | all | **Never.** Every layer and filter is re-rendered every frame | - | `record.rs` doc; no cache type found |
| Pipelines / shaders | classic, GPU | Pipeline caches (`wgpu::PipelineCache`) for startup | - | classic #524 (0.5.0); GPU #1981 (0.4.0) |

Which parameters animate cheaply: in classic, opacity, blend and transform of
a layer are just encoding values, so changing them costs a re-encode plus a
full frame, like any change. In sparse, a blur radius or opacity change
re-renders the layer and its filter passes, the same as a content change. No
parameter is retained, so none is cheaper to animate than another,
beyond the cost of re-flattening transformed paths.

## Looked for and not found

- Any backdrop-reading effect (backdrop blur, backdrop blend) implemented
  or in an open PR, in any of the three renderers. Only the unimplemented
  `BackgroundImage` filter source and the Blitz checklist item.
- Any retained rasterized layer, cached filter output, or "render to
  retained texture" API. The Blitz issue asks for one. GPU external
  textures (#1824) are the only hook, and the cache would be the caller's.
- Linear-light blending or wide-gamut / HDR targets: no option found in the
  pinned sources or upstream lib docs (not exhaustively searched upstream).
- Dithering of gradients: none.
- Shadows other than the analytic blurred rounded rect and the drop-shadow
  filter (no path-shaped analytic shadow, no elevation or light-model
  shadow).
- Elliptical or per-corner radii for the blurred rect: open #1245.
- The Zulip discussions (#1611's rationale for removing recordings, filter
  design threads): Zulip renders with JS only and could not be read.
  Treat as unsearched.
- Vello's own `doc/` roadmap after 2023 (`doc/roadmap_2023.md` is the one
  #476 links). No newer roadmap document was found; the quarterly blog
  stopped after Q1 2026.

## Contradictions between sources

- **Recordings.** OQ-23 and the 2026-12-12 update in
  `research/renderer-damage-findings.md` say sparse renderers expose no way
  to retain or replay a recording. That is true now, but it was not always
  so: a strip-caching recording API existed from 2025-08 (#1137) until
  2026-05 (#1611) and was deliberately removed. Our earlier notes did not
  record that it existed. This history is evidence on the retention
  question.
- **Masks on the GPU renderer.** Pin docs: "Mask layers ... will panic"
  (`PIN/.../vello_hybrid/src/lib.rs:50-52`; `push_mask_layer` documented to
  always panic, `PIN/.../vello_hybrid/src/scene.rs:855-862`). Upstream:
  draws and layers with a mask panic (#2121).
  Consistent in effect, but the Blitz issue lists alpha and luminance
  masking as open even though CPU has pixmap masks. The difference is mask
  *from scene content* (CSS `mask`), which no sparse renderer does.
- **Renderer-damage findings (August) said `vello_hybrid` had "filter-region
  machinery landing (merged PR #1734)"**. #1734 only moved filter-region
  deallocation to the end of the frame; GPU filters landed earlier
  (#1494, 0.0.7, 2026-03-24).
- **CPU blurred rect** used σ/√2 until 2026-12-11 (#2043, #2062), so CPU,
  GPU and the GaussianBlur filter disagreed on the same σ before that.
  Measurements taken at the pin inherit this.
- `PIN` `filter_effects.rs` says single primitives only; upstream says
  linear chains. Both are right for their dates.

## Change since this repo's earlier notes

OQ-8 (`plan/open-questions.md:64-73`) last said filters and blur were "not
re-researched". Since the August survey: GPU (hybrid) gained a rewritten
scheduler (#1759), drop-shadow-only, anisotropic blur, inverse blurred rects,
linear filter chains and viewport-clipped filter layers. Colour matrix is close
(#1765). Masks and backdrop effects are still absent on the GPU path. Classic
gets no new filters. The pin predates all of these except the hybrid filters
themselves and the analytic blurred rect.

## Leads for other areas

- **Synthesis:** Vello's split is clean evidence for the Part 4 question.
  Per-pixel-local effects (opacity, blend, clip, luminance mask) fold into
  the fine pass with no offscreen in classic, and into the parent stream in
  CPU. Neighbourhood effects force a separately rendered layer in every
  renderer. The GPU renderer pays an intermediate texture for *every* layer,
  local ones included.
- **impeller-design / skia-layers:** compare the decimate-then-13-tap blur
  (`gaussian_blur.rs`) with Skia's and Impeller's downsampled blurs, and
  their bounds expansion (filter vs source expansion).
- **chrome / fuchsia-ca-css:** Vello's filter API is modelled on W3C Filter
  Effects (`FilterSource::BackgroundImage` etc.) and driven by Blitz's CSS
  needs (#1491, #1695). The CSS-driven priority order (blur, drop shadow,
  colour matrix, then backdrop and masks) is a usage signal.
- **Synthesis, retention:** the add-then-remove of cached strips (#1137 →
  #1611) is an instance of the charter's "cache added and later removed".
  A gatherer with Zulip access should get the stated downsides.

## Where I stopped

Status: complete for round 1. All charter questions for this area are
covered above: support table, implementation, roadmap, retention, the
contradictions with earlier notes, and leads.

Optional follow-ups, none started:
- the Zulip thread linked from #1611 on why recordings were removed (needs
  a JS-capable reader);
- the bodies of #784 (render-graph design) and #1296;
- a check of upstream `vello_gpu` sources for any linear-light blending or
  HDR target option;
- confirming that `vello_cpu` u8/f32 blending works in sRGB-encoded values,
  in `vello_cpu/src/fine/` (pin) or upstream.
