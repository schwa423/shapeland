# Findings: renderer damage & retained-scene survey
Status: Findings — draft for review
Date: 2026-08-17
Charter: [renderer-damage.md](renderer-damage.md) · Feeds: design/002 (pre-approval), the `render` trait, upstream advocacy · Resolves/refines: OQ-19, parts of OQ-8

**Biggest surprise:** the damage-rect API we planned to *propose* upstream
already exists as an open Vello PR —
[linebender/vello#1737](https://github.com/linebender/vello/pull/1737)
adds `RenderRegion` damage-rect rendering to `vello_hybrid` (open since
2026-07-09, maintainers engaged) — so the advocacy posture flips from
"propose" to "support, land, and consume".

## Update (2026-12-12)

Re-checked against primary sources: the GitHub PR threads, crates.io, the
upstream `main` README, ARCHITECTURE.md and source, and a local Fuchsia
checkout. The August sections below are kept as the snapshot they were;
this section records what has changed since.

**`vello_hybrid` is now `vello_gpu`, and it is upstream's main GPU path.**
The crate continues under the new name: `vello_gpu` 0.3.0 (2026-10-02)
follows `vello_hybrid` 0.2.0 (`vello_gpu` 0.1.0 was an empty name
reservation), and 0.5.0 shipped 2026-12-07. The `sparse_strips/`
directory is gone; the crates sit at the repo top level. The upstream
README now presents three renderers: `vello_cpu` ("currently overall more
mature"), `vello_gpu` ("intended to become the primary renderer for
production GPU use cases as it matures"), and the original compute
renderer `vello`, now described as experimental, with its source moved
under `research/` (still released; 0.12.1 on 2026-12-07).

**The August PR stack closed unmerged; most of it landed in other forms.**

| August PR | Outcome |
|---|---|
| #1737 region rendering, with strip culling | Closed 2026-12-11, superseded by [#2162](https://github.com/linebender/vello/pull/2162) "vello_gpu: Add RenderOptions::region": **open**, no merge conflicts |
| #1783 `ClearSettings` | Superseded by [#1869](https://github.com/linebender/vello/pull/1869), merged 2026-09-09 |
| #1786 rect-clip fast path, encode-time culling | Superseded by [#1916](https://github.com/linebender/vello/pull/1916) (`push_clip_rect`) and [#1926](https://github.com/linebender/vello/pull/1926) (rects under rect clips stay on the GPU fast path), merged September; [#1954](https://github.com/linebender/vello/pull/1954) (cull line segments outside the clip during flattening), merged 2026-10-30 |
| #1784 rect-quad edge coverage matching the strip rasterizer (#1785 for glyphs) | Still **open** |

**The damage-region API is not in `main` yet, and its successor drops
culling.** #2162 keeps only the confinement: every draw into the root
target is issued once per rectangle under its scissor, after overlapping
rectangles are split into disjoint ones, and pixels inside the rectangles
match a full render byte for byte (except a viewport clear on float
targets). Its description is explicit that "a non-empty region saves no
scene preparation, and draws into the target repeat per rectangle, so
with several rectangles the GPU time can exceed a full render's", and
that to skip work you should "record only what's needed". The maintainers
steered this way in the #1737 review, preferring to fix the rasterizer
divergences rather than add a culling concept next to clipping.

**Recording is per frame.** `vello_common::record` is a shared
intermediate representation ("record, then plan, then execute") that both
sparse-strips renderers rebuild every frame; neither exposes a way to
retain or replay a recording, or a subgraph's strips, across frames.
`vello_gpu` still renders every layer into its own intermediate texture
each frame. What *has* landed is external textures as paints
([#1824](https://github.com/linebender/vello/pull/1824)): a texture we
own can be drawn into a scene, which is the hook for caching at the
raster level.

**Spinel was deleted from the Fuchsia tree** on 2026-10-15 in commit
`a5fc72a2b3140ca1cffd6bdc777509a49cba8701` ("[graphics][compute] Remove
spinel and C compute"), together with `spinel-vk-rs`, `radix_sort` and
the rest of the C/Vulkan compute directory, and the remaining Spinel
backend code in Carnelian. The last commit containing it is its parent,
`e6d45db4f47ad782e436af136eeead11dbfa268a`; the Spinel links below now
point there. Forma and `surpass` remain at
`src/graphics/lib/compute/`, alongside `rive-rs`.

### What this means for Shapeland

1. **Cost that tracks damage now has to be produced above the renderer.**
   With #1737's strip culling gone, a region render confines *pixels*,
   not *work*: scene preparation tracks whatever we record, and draw
   submission repeats per rect. The levers are ours: record only the
   subgraphs whose bounds intersect the damage (the scene-side culling of
   OQ-7, now required rather than optional), and record under a
   `push_clip_rect` of the damage bounds so #1954 culls flattening work
   outside it. OQ-18's question changes accordingly.
2. **Fewer, larger rects.** Per-rect draw repetition makes the rect count
   a GPU cost, which adds a term to OQ-6 and OQ-17: the backend adapter
   should hand `vello_gpu` a small merged set (or a bounding box) rather
   than a fine tile-granular disjoint view, since #2162 splits overlaps
   itself.
3. **Cross-frame reuse was never Vello's, and still isn't.** Reusing
   unchanged subgraphs between frames (OQ-23) is a layer we build: cached
   transforms and bounds on the scene side, and, where a subgraph is
   stable under translation, a rasterized cache drawn back through
   external textures. Retained, reusable strips would be the
   renderer-level version; it remains the speculative upstream ask 5
   below, now with a natural place to hang it (the recording stage).
4. **No change of renderer, one migration.** The pinned build (the #1786
   head, carrying the old #1737) still builds and passes our byte-exact
   oracle. Plan: stay pinned until #2162 merges, then migrate once to
   upstream `vello_gpu` (rename, `RenderOptions`, re-check byte-exactness
   against #1784's status). Don't take M5 cost measurements on the old
   pin, since its culling won't exist upstream.

## Provenance and method

Everything below was verified against primary sources during this run
(2026-08-17). Versions examined:

- **Vello**: crates [vello 0.10.0](https://docs.rs/vello/latest/vello/)
  (released 2026-08-14),
  [vello_cpu 0.2.0](https://docs.rs/vello_cpu/latest/vello_cpu/),
  [vello_hybrid 0.2.0](https://docs.rs/vello_hybrid/latest/vello_hybrid/)
  (2026-08-07); GitHub `linebender/vello` main + open PRs; the
  [Linebender Q1 2026 update](https://linebender.org/blog/tmil-25/).
- **Forma, Spinel, Carnelian**: Fuchsia tree at `refs/heads/main`, commit
  `d47db5b8e548670193f123393d3da28f1290e4be` (2026-08-17), read via
  gitiles (raw source downloaded and read directly, not summarized).
- **Impeller/Flutter**: flutter/flutter GitHub issues & PRs, Impeller
  README.

Flagged limitation: the [Linebender Zulip #vello
channel](https://xi.zulipchat.com/#narrow/channel/197075-vello) is a
JS-only app and is not indexed by search engines, so Zulip threads could
not be read from this environment. The GitHub PR threads cited below are
the verifiable public venues for the partial-rendering discussion; the
Zulip channel is where design follow-ups (e.g. LaurenzV's promised
clip-rect proposal, see below) will likely appear. Treat "no Zulip thread
found" as *unsearched*, not *nonexistent*.

---

## Vello

Vello is now effectively **three engines in one repo**: classic `vello`
(GPU compute-centric, wgpu compute shaders), and the `sparse_strips/`
family — `vello_cpu` (CPU-only) and `vello_hybrid` (CPU sparse-strip
generation + GPU raster pipeline) — which the
[sparse_strips README](https://github.com/linebender/vello/blob/main/sparse_strips/README.md)
describes as "a new implementation for Vello" not yet production-ready,
planned to move to the repo top level. Classic vello's README still
[warns it is alpha](https://github.com/linebender/vello/blob/main/README.md)
(blur/filters, conflation artifacts, GPU memory strategy, glyph caching
all open). The Q1 2026 update calls vello_hybrid
["roughly beta quality"](https://linebender.org/blog/tmil-25/). A unified
"Vello API" abstraction was attempted and abandoned per the same post.
Active development energy is visibly on the sparse-strips side.

### 1. Scene model

- **Classic `vello`**: [`Scene`](https://docs.rs/vello/latest/vello/struct.Scene.html)
  is a CPU-side retained *encoding* ("a sequence of drawing commands,
  their context, and the associated resources"). It supports
  `Scene::append(&other, Option<Affine>)` — genuine encoding-level
  fragment reuse (the transform is applied to the appended fragment) —
  plus `reset()`. **Nothing is retained GPU-side across submissions**:
  every `render_to_texture` call re-uploads and re-runs the full pipeline
  (binning → coarse → fine) over the whole encoding. So incremental
  mutation exists at the encoding layer (keep fragments, re-append), but
  not at the GPU-structure layer.
- **`vello_cpu`**: immediate-mode
  [`RenderContext`](https://docs.rs/vello_cpu/latest/vello_cpu/) (set
  paint, fill/stroke, `render()` into a `Pixmap`). Strips are regenerated
  per frame. The first cross-frame retained structure is glyph caching
  (atlas-based, via the new Glifo crate, per the
  [Q1 2026 post](https://linebender.org/blog/tmil-25/)).
- **`vello_hybrid`**: same CPU-side model; GPU consumes generated strips
  per frame ([docs](https://docs.rs/vello_hybrid/latest/vello_hybrid/)).

### 2. Damage support

- **Released crates: none.** `RenderParams` (classic) is width / height /
  base color / AA config — no damage, clip, or viewport-offset parameter
  ([Renderer docs](https://docs.rs/vello/latest/vello/struct.Renderer.html)).
  `vello_cpu` 0.2 likewise has no region API.
- **In flight:**
  [PR #1737 "vello_hybrid: Partial (damage-region) rendering via RenderRegion"](https://github.com/linebender/vello/pull/1737)
  (AdrianEddy, open 2026-07-09, last updated 2026-08-14). Verified from
  the PR body and comments:
  - API (after a review reshape): `RenderConfig { load: TargetLoad,
    scissors: &[RectU16] }` — a set of **pairwise-disjoint** damage
    rects; each root pass replays its draw sequence once per rect under
    that rect's scissor (dynamic pass state, target load paid once).
    Overlapping input is normalized to a disjoint set to avoid
    double-compositing translucent content.
  - The scheduler **culls root strips falling outside every rect before
    they reach the GPU**; intermediate layer/atlas targets are never
    culled or scissored. Byte-exactness (partial render ≡ full render
    inside rects; untouched pixels outside) is a hard invariant, which
    surfaced real CPU-vs-GPU rasterization divergences now being fixed in
    split-out PRs [#1784](https://github.com/linebender/vello/pull/1784),
    #1785.
  - Pairs with [PR #1783 `ClearSettings`](https://github.com/linebender/vello/pull/1783)
    (LaurenzV): `DontClear` when damage is repainted opaquely, rect
    clears when not.
  - Maintainer stance (from the thread): welcoming; taj-p suggested the
    consumer-driven decomposition; LaurenzV prefers fixing the
    rasterization-divergence bugs first and wants to design a
    `push_clip_rect` integer fast path himself; encode-time culling split
    into [PR #1786](https://github.com/linebender/vello/pull/1786).
    All three PRs (#1737, #1783, #1786) were still open on 2026-08-17.
- **Cost model.** For classic vello, per-rect rendering repeats *the
  entire* CPU encode/upload/binning per submission; rasterization work
  concentrates on the target's tiles (the 2020
  [vision doc](https://github.com/linebender/vello/blob/main/doc/vision.md)
  explicitly claims the tile pipeline "only do[es] work within the
  viewport" and names incremental present as a design goal — note that
  doc is archived/2020-era). Design 002's characterization — binning ∝
  scene per rect, raster ∝ rect area — is structurally confirmed but not
  quantitatively verified; that stays an M5 measurement. For
  vello_hybrid + #1737: **render-call CPU and GPU cost track damaged
  area, but scene-build (flattening + strip generation) still tracks
  whole-scene size** unless the caller culls at encode time — the PR
  author's own engine "culls at encode time, so on a partial frame the
  vello `Scene` only ever receives content intersecting the damage".

### 3. Renderer-derived damage

None, in any of the three. There is no retained scene to diff; issue
[#1030](https://github.com/linebender/vello/issues/1030) (implement
`Hash` on `Scene` for UI-side diffing) is closed. Damage must come from
above.

### 4. Target interop

`render_to_texture(&Device, &Queue, &Scene, &TextureView, &RenderParams)`
— caller-provided `wgpu::TextureView`, required `Rgba8Unorm` +
`STORAGE_BINDING` (classic). vello_hybrid renders through ordinary
raster passes to a texture view (also a WebGL backend). Vello never owns
a render target and has no readback API; readback and surface presentation
are the caller's wgpu problem (docs recommend an intermediate texture +
`TextureBlitter`). This validates design 002's ownership assumption
verbatim.

### 5. Trajectory & advocacy

Effects/layers (OQ-8): classic vello — layers (`push_layer`, blend,
alpha, luminance masks) and special-cased `draw_blurred_rounded_rect`
exist; general blur/filters remain the open tracking issue
[#476](https://github.com/linebender/vello/issues/476) (open since
2024-02, initial impl PR #784). Sparse strips: vello_cpu supports simple
filters single-threaded ("complex filter graphs… will panic";
multithreaded filters unsupported, per
[docs](https://docs.rs/vello_cpu/latest/vello_cpu/)); vello_hybrid has
filter-region machinery landing (merged PR #1734). Concrete upstream asks
are in the shortlist section below.

---

## Forma (Fuchsia tree)

The standalone [google/forma](https://github.com/google/forma) repo was
archived 2024-07-18; the live code is in-tree at
[`src/graphics/lib/compute/forma`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/forma/)
(+ [`surpass`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/surpass/)
beneath it), and it is Carnelian's **only** render backend —
[`carnelian/src/render/generic/`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/lib/ui/carnelian/src/render/generic/)
contains just `forma/`; the old Spinel backend is gone.

### 1. Scene model

Fully retained.
[`Composition`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/forma/src/composition/mod.rs)
holds `FxHashMap<Order, Layer>` plus a shared `LinesBuilder` of retained,
flattened geometry keyed by `GeomId`;
[`Layer`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/forma/src/composition/layer.rs)
supports `insert(path)`, `clear()`, `set_transform`, `set_props`,
`enable/disable`, with interned props and geometry garbage-collection.
Mutation is genuinely incremental — you edit layers in place across
frames.

### 2–3. Damage support / renderer-derived damage (the known example, characterized precisely)

Forma **derives damage itself, per target buffer, at 16×16-pixel tile
granularity** (`TILE_WIDTH = TILE_HEIGHT = 16`,
[surpass/src/lib.rs](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/surpass/src/lib.rs)).
Mechanism, from source:

- Each `Layer` carries `is_unchanged: SmallBitSet` — one bit **per
  buffer-cache id**. Any mutation (`insert`, `clear`, `set_order`,
  `set_transform`, `set_props`) clears *all* bits; at the end of a render
  into a given cache, the renderer sets that cache's bit
  ([layer.rs](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/forma/src/composition/layer.rs),
  [renderer/cpu.rs](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/forma/src/renderer/cpu.rs)).
- A [`BufferLayerCache`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/forma/src/buffer.rs)
  ("enables forma to skip rendering to buffer regions that have not
  changed") is created per target buffer and holds `clear_color`,
  `Vec<CachedTile>`, and dimensions; dimension change invalidates it.
- Per tile, the
  [`tile_unchanged_pass`](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/surpass/src/painter/layer_workbench/passes/tile_unchanged.rs)
  skips painting (`TileWriteOp::None`) iff: clear color unchanged ∧ the
  tile's covering-layer *count* equals last frame's ∧ every covering
  layer's `is_unchanged` bit is set for this cache.
- **Contract:** skipped tiles are simply *not written* — the target must
  retain its previous contents (buffer.rs's doc-example demonstrates a
  zeroed buffer staying zeroed when nothing changed). With one cache per
  swapchain image, each image is healed independently — this **subsumes
  blit-forward entirely**: an A/B image that is two frames stale just
  gets two frames' worth of tiles repainted, because its cache bits say
  so. This is exactly what Carnelian does: a per-image
  `buffer_layer_cache`
  ([image.rs](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/lib/ui/carnelian/src/render/generic/forma/image.rs),
  [context.rs](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/lib/ui/carnelian/src/render/generic/forma/context.rs)),
  and Carnelian's scene layer passes only `pre_clear` — no
  pre-copy-based blit-forward in the forma path.
- **Damage is never reported out.** `CpuRenderer::render` returns `()`;
  there is no API to learn which tiles were repainted. Present-time
  damage hints for a display/compositor must still be computed above the
  renderer.
- **Cost model (important nuance):** every frame runs
  `LinesBuilder::build` (transform application), `Rasterizer::rasterize`,
  and `sort` over **all retained geometry of enabled layers** —
  whole-scene cost — before the paint stage skips unchanged tiles
  ([renderer/cpu.rs](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/graphics/lib/compute/forma/src/renderer/cpu.rs)).
  Only *painting* tracks damaged area. An optional `crop: Option<Rect>`
  (Carnelian's `render_with_clip` passes it) further confines painting.
- Tile caching is **CPU-renderer only**; the in-tree wgpu backend
  (`renderer/gpu.rs`) has no cache (matches the archived README's
  "currently available on CPU").

### 4. Target interop

Forma renders on the CPU into a caller-provided `&mut [u8]` + `Layout`
(row-major with stride). Carnelian maps sysmem `BufferCollection`s and
hands forma the mapped bytes; `RenderExt` pre/post-copies are CPU
`memcpy`s with explicit `zx_cache_flush` for RAM-coherent buffers
([context.rs](https://fuchsia.googlesource.com/fuchsia/+/refs/heads/main/src/lib/ui/carnelian/src/render/generic/forma/context.rs)).
Ownership is trivially application-side. Readback is free (it's CPU
memory).

### 5. Trajectory

No effects/filter pipeline (no blur; styling is fills/blends). Upstream
repo archived; in-tree code is load-bearing for Carnelian but
maintenance-mode in character (uncertainty flag: commit activity not
audited in this run). The "must drop in unmodified" constraint is
realistic: its `Composition`/`Layer`/cache API is stable and matches the
shape our `render` trait needs to accommodate.

---

## Spinel (Fuchsia tree)

*Deleted from the tree 2026-10-15 (see the Update section); links below
are pinned to the last commit containing it.* Lived at
[`src/graphics/lib/compute/spinel`](https://fuchsia.googlesource.com/fuchsia/+/e6d45db4f47ad782e436af136eeead11dbfa268a/src/graphics/lib/compute/spinel/)
(C, Vulkan compute), with Rust bindings in `spinel-vk-rs`. No longer used
by Carnelian.

### 1. Scene model

The most retained of all four. From
[spinel.h](https://fuchsia.googlesource.com/fuchsia/+/e6d45db4f47ad782e436af136eeead11dbfa268a/src/graphics/lib/compute/spinel/include/spinel/spinel.h):
paths and **rasters** (rasterized paths) are GPU-resident, refcounted
handles reusable across frames; `spinel_composition_place(rasters,
layer_ids, txtys, count)` places retained rasters each frame (the API
takes a per-place integer translation, but no shader ever applied it;
corrected 2026-12-12, see [subgraph-reuse.md](subgraph-reuse.md));
compositions and stylings have `seal`/`unseal`/`reset` lifecycles.
Rasterization cost is amortized only for rasters re-placed where they
were rasterized; any movement forces re-rasterizing.

### 2. Damage support

No diffing, but a **native tile-aligned render clip**: the Vulkan
swapchain-submit extension chain
([spinel_vk_types.h](https://fuchsia.googlesource.com/fuchsia/+/e6d45db4f47ad782e436af136eeead11dbfa268a/src/graphics/lib/compute/spinel/platforms/vk/include/spinel/platforms/vk/spinel_vk_types.h))
includes `compute_render` with a `spinel_pixel_clip_t` ("clip is dilated
to tile boundaries"), which becomes a `tile_clip` push constant limiting
the render dispatch
([swapchain_impl.c](https://fuchsia.googlesource.com/fuchsia/+/e6d45db4f47ad782e436af136eeead11dbfa268a/src/graphics/lib/compute/spinel/platforms/vk/swapchain_impl.c)).
So fine-raster/shade cost tracks clip area; composition sort (TTCK keys)
tracks whole-composition size. Single rect only — a damage *list* would
need one composition submit per rect or a bounding box.
`spinel_composition_set_clip` additionally clips at placement time.

**Aspirational-comment trap:** the header says `graphics_store` "Stores
changed swapchain tiles to `.image`" — but the current implementation does
a **full-extent** `vkCmdCopyBufferToImage` of Spinel's internal
storage-buffer surface into your `VkImage` every submit
(swapchain_impl.c, `GRAPHICS STORE` block). Per Josh (who knows this
history first-hand): the per-changed-tile store was planned but never
built, rather than something that shipped and regressed — and more broadly,
everything about Spinel in Fuchsia is thoroughly stale (cf. Carnelian's
Spinel backend removal, §4 above). Either way the practical fact stands:
today you'd pay a full-surface copy per frame on top of the clipped render.
Treat Spinel as a *design reference* (retained model, interop contract,
tile-aligned clip), not a live target.

### 3. Renderer-derived damage

None. (Header TODOs mention composition boolean algebra and hit
detection, not diffing. `styling_impl.c` carries a TODO to "Only flush
what has changed" — fxbug.dev/42052239.)

### 4. Target interop

The most explicit contract of the four, and a good template for what a
Fuchsia-grade boundary looks like: submit-time extension chains for
semaphore import (wait/signal, binary or timeline), queue-family
acquire/release, `VkImageLayout` prev/next handling, caller-provided
`VkImage` + `VkQueue` + `VkCommandBuffer` for the store, and a
`compute_copy` readback path to a `VkBuffer` (comment: "assumes any copy
is to the host for debugging purposes"). Note Spinel renders into its
*own* storage buffer and stores out — it never renders directly into
your image.

### 5. Trajectory

Compute-heavy Vulkan design, benchmarked via `spinel-vk-bench`
([compute README](https://fuchsia.googlesource.com/fuchsia/+/e6d45db4f47ad782e436af136eeead11dbfa268a/src/graphics/lib/compute/README.md)).
Investment level unclear (uncertainty flag); with Carnelian off Spinel,
Forma is the realistic port target, as plan/background.md already
assumes.

---

## Impeller (comparative reference)

- **Scene model:** immediate-mode — renders Flutter's `DisplayList` each
  frame through the entity/render-pass framework; what is "retained" is
  compiled machinery (offline shader compilation, "all pipeline state
  objects are built upfront", explicit caching), not scene content
  ([Impeller README](https://github.com/flutter/flutter/blob/master/engine/src/flutter/impeller/README.md)).
- **Damage architecture:** computed **above** the renderer by layer-tree
  diffing in Flow, gated by a per-surface `supports_partial_repaint`
  flag ([flutter/engine#30704](https://github.com/flutter/engine/pull/30704));
  buffer-age ("existing damage") is supplied by the embedder via a
  `populate_existing_damage` callback
  ([flutter#110231](https://github.com/flutter/flutter/issues/110231)).
  The renderer *consumes* damage as a clip; with Impeller this was
  reworked to render into a **full-size offscreen and blit the damage
  region** to the onscreen ([flutter#161626](https://github.com/flutter/flutter/pull/161626)),
  after the earlier offset-small-texture approach proved "very vulnerable
  to bugs in the renderer". Tracking issue for Impeller DRM:
  [flutter#124526](https://github.com/flutter/flutter/issues/124526)
  (closed via engine#40959). Partial repaint was originally enabled for
  iOS/Metal ([engine#28801](https://github.com/flutter/engine/pull/28801));
  disabled on iOS simulators
  ([flutter#138125](https://github.com/flutter/flutter/issues/138125)).
  Current Android/desktop status: **not verified this run** — sources
  found were secondary/marketing; treat as unknown.
- **Renderer-derived damage:** none.
- **Lesson for Shapeland:** a production system running exactly design
  002's default architecture — diff above the renderer, buffer-age
  bookkeeping, renderer consumes a clip + blit — including the
  full-size-offscreen choice mirroring 002's "comparison mode"
  alternative, adopted there for robustness over the translated-scratch
  equivalent.

---

## Impedance-mismatch matrix

*August snapshot. For `vello_gpu` (formerly hybrid) after #2162, "Render
cost tracks damaged area" is weaker than shown: no strip culling, draws
repeat per rect. See the Update section.*

Scoring against Shapeland's needs. ✓ = good fit, ~ = partial/with
caveats, ✗ = absent. "hybrid+1737" = vello_hybrid assuming PR #1737 (+
#1783/#1786) lands.

| Need | vello (classic) | vello_hybrid (+#1737) | vello_cpu | Forma (in-tree) | Spinel | Impeller (ref) |
|---|---|---|---|---|---|---|
| Retained scene w/ incremental mutation | ~ (encoding fragments via `Scene::append`; no GPU retention) | ~ (same encoding layer) | ~ | ✓ (retained `Composition`/`Layer`) | ✓ (retained paths/rasters/composition) | ✗ |
| Consumes damage hints (rect list) | ✗ (no API) | ✓ (disjoint rect list, scissored, byte-exact) | ✗ | ~ (single `crop` rect) | ~ (single tile-aligned clip per submit) | ~ (single clip, engine-internal) |
| Derives own damage | ✗ | ✗ | ✗ | ✓ (per-buffer 16×16-tile diffing; not reported out) | ✗ | ✗ |
| Render cost tracks damaged area | ~ (raster yes; encode+binning ∝ scene, repeated per rect) | ~ (render call yes; scene-build ∝ scene unless encode-culled) | ~ (paint sparse; strip gen ∝ scene) | ~ (paint ∝ changed tiles; lines/raster/sort ∝ scene) | ~ (clipped render; sort ∝ composition; full-surface store copy) | ~ (clip + blit; full LT walk) |
| App-side target ownership | ✓ (caller's `TextureView`) | ✓ | ✓ (caller's byte buffer) | ✓ (caller's byte buffer) | ~ (renders to internal buffer, stores to caller's `VkImage`) | ✓ (wraps onscreen) |
| Readback for PixelsMatch | DIY via wgpu | DIY via wgpu | trivial (CPU) | trivial (CPU) | ✓ (`compute_copy`, debug-oriented) | n/a |
| Effects/layers trajectory (OQ-8) | ~ (layers ✓; blur/filters open [#476](https://github.com/linebender/vello/issues/476)) | ~ (filters landing; masks/blends partial) | ~ (simple filters, 1-thread) | ✗ | ✗ | ✓ (full filter stack) |
| Fuchsia portability | ✗ (wgpu/compute; not in tree) | ✗ (not in tree) | ~ (pure CPU, but not in tree) | ✓ (in tree, Carnelian-proven, sysmem-native) | ✓ (in tree, Vulkan-native) | n/a |

No renderer gives us "cost strictly ∝ damaged area". In every engine some
per-frame term scales with whole-scene size (encode/binning for vello,
lines/raster/sort for Forma, TTCK sort for Spinel, layer-tree walk for
Flutter). The damage win is real but applies to the *raster/paint/blit*
terms — which is precisely design 002's stated thesis scope
("rasterization/blit economics"), now confirmed rather than assumed.

## Implications for the `render` trait

1. **Both modes are real; keep both.** Consume-hints (vello family,
   Spinel, Impeller-style) and derives-own-damage (Forma) both exist in
   the wild. The fork sketched in design 002 is confirmed — but Forma's
   variant is *stronger* than 002 assumes, see contradiction (c) below.
2. **Damage hints should be a rect list with known disjointness.**
   #1737 requires pairwise-disjoint rects (normalizing internally);
   Spinel and Forma take one rect. The trait should hand backends the
   001 `Damage` list plus a cheap way to get (a) an overlap-reduced list
   and (b) a bounding rect, letting each backend take what it can use.
   This also independently validates 001's decision to put overlap
   reduction in the damage crate.
3. **A derives-own-damage backend needs per-target persistent state and
   preserved target contents, and makes blit-forward optional.** Forma's
   contract is: give each target a stable identity (its cache), never
   clobber a target's pixels between frames, and the renderer heals each
   target independently — no blit-forward step at all. The frameloop must
   let a backend declare this mode and then *skip* the blit stage, or we
   pay for both.
4. **Even a derives-own-damage backend does not emit damage.** Forma
   returns `()`. If the platform wants present-damage hints (display
   controller / compositor), the scene side must compute rects anyway.
   So scene-side damage computation (M3) is load-bearing in *both* modes
   — the modes differ only in who applies damage to pixels, not in
   whether we track it. This resolves 002's worry about
   "double-tracking": tracking above the renderer is unconditionally
   required; what's conditional is the blit/render plumbing below.
5. **Target creation/ownership on the application side is validated
   everywhere** — with one wrinkle: Spinel-shaped backends render into
   renderer-internal storage and *store out* to the caller's image. The
   trait's contract should be "renderer leaves the target containing the
   result" rather than "renderer draws directly into the target", so
   store-out backends fit.
6. **Scratch-texture strategy note:** Impeller deliberately moved *away*
   from offset-small-texture rendering to full-size-offscreen + blit for
   robustness ([flutter#161626](https://github.com/flutter/flutter/pull/161626));
   and vello_hybrid's #1737 discussion likewise flagged that
   region-sized scratch targets need a currently-missing render offset.
   002's per-rect translated-scratch plan is still the right
   thesis-demonstrating default, but its comparison-mode flag is more
   than an oracle — it is the industry-proven fallback.

## Upstream asks for Vello (shortlist)

*Status 2026-12-12: ask 1 now means #2162 and #1784 (#1783's clears
landed as #1869); ask 2 landed as #1916, #1926 and #1954. Asks 3 to 5 are
unchanged.*

In priority order; venues are the linked PRs and the
[#vello Zulip channel](https://xi.zulipchat.com/#narrow/channel/197075-vello):

1. **Help land #1737/#1783** ([RenderRegion/scissors + ClearSettings](https://github.com/linebender/vello/pull/1737)).
   Shapeland is a motivated consumer with a measurable damage-driven
   frame loop — exactly the "real-world usage" evidence the thread asks
   for. Concretely: review, test against our workloads, and report
   numbers from M5's counters.
2. **`push_clip_rect` / encode-time culling** — LaurenzV explicitly
   wants to design this himself
   ([#1737 comment, 2026-07-31](https://github.com/linebender/vello/pull/1737#issuecomment-5140496881));
   [#1786](https://github.com/linebender/vello/pull/1786) is the opening
   move. This is the piece that makes *scene-build* cost track damage,
   the biggest residual whole-scene term. Our ask: keep the API
   expressible as "damage rects in, culled encode out" without a
   retained scene.
3. **Render origin/offset parameter** so a region-sized scratch target
   can render a scene window without re-encoding a translated scene.
   AdrianEddy called this "worth a separate issue" in #1737; as of this
   run no such issue exists — **we could file it**, citing design 002's
   translated-scratch pattern as the use case. Applies to both hybrid
   and classic.
4. **RenderRegion for classic `vello`** (a damage/viewport rect in
   `RenderParams`): plausible per the vision doc's incremental-present
   framing, but classic vello is in maintenance-alpha while sparse
   strips matures — lower expected ROI; raise only after 1–3.
5. **(Speculative, hold.)** Reified/reusable binning or scene-fragment
   generations for cross-frame reuse. No current API surface to hang it
   on and the sparse-strips redesign is midway; revisit after the dust
   settles rather than asking now.

## Contradictions with design/002 (do not edit 002 here; process in review)

- **(a) "Vello … has no damage-rect API" is now only true of released
  crates.** [PR #1737](https://github.com/linebender/vello/pull/1737)
  adds one to vello_hybrid, with maintainer buy-in on direction. 002
  should acknowledge vello_hybrid as a candidate backend (or explicit
  non-choice with reasons: beta quality, raster- not compute-based,
  wgpu-compatible either way), and its "candidate for upstream Vello
  advocacy" sentence should become "support the in-flight upstream work"
  (asks list above).
- **(b) The per-rect translated-scratch strategy stands for classic
  vello, but is no longer the only shape on offer.** If the backend is
  vello_hybrid + #1737, the primary path becomes a *single* multi-rect
  scissored render — no scratch texture, no per-rect scene translation,
  no per-rect binning repeat. 002's primary-path description is
  backend-specific and should be framed as such. Also note Impeller's
  documented retreat from the offset-scratch approach on robustness
  grounds (implication 6) — strengthens keeping the full-render
  comparison mode as a first-class fallback, which 002 currently
  justifies only as an oracle.
- **(c) The "derived inside the renderer" arm underestimates Forma.**
  002 says such a backend "either reports damage out or simply repaints
  incrementally". Verified reality: Forma *only* repaints incrementally
  — per target buffer, at tile granularity, requiring preserved target
  contents — and reports nothing out. Consequences for 002's frame loop:
  blit-forward must be skippable per-backend (Forma-mode subsumes it),
  and 002's step 4 invariant (`PixelsMatch(current, one_ago)`) does not
  hold in Forma mode (current is healed directly to frame N state, never
  passing through an N−1-identical state). The Fuchsia-port paragraph
  ("swaps those two crates and keeps the rest") silently assumes the
  blit-forward frameloop survives the swap; with Forma it wouldn't.
- **(d) Scene-side damage tracking is required even in
  renderer-derived mode** (present-damage hints; Forma emits nothing).
  002's "the frame loop intersects/defers rather than double-tracking"
  should be revised: tracking always happens above; only pixel
  application is delegated.
- **(e) 001 interaction (informational, not a 002 change):** #1737
  requires pairwise-disjoint rects and normalizes overlap internally;
  Spinel/Forma take a single rect. 001's tolerate-overlap +
  merge-on-add policy remains compatible, but the damage crate should
  eventually offer a disjoint-iteration or bounding-box view so backends
  don't each re-normalize — consistent with 001's own "normalizing
  implementation can drop in later".
- **(f) Confirmations worth recording:** `render_to_texture` does take a
  caller `TextureView` (`Rgba8Unorm` + `STORAGE_BINDING`) — 002's
  ownership story checks out; the thesis scoping ("rasterization/blit
  economics", scene-side culling later) matches every surveyed engine's
  cost structure; and buffer-age-style history (001) is exactly how
  Flutter's production partial repaint is plumbed
  ([populate_existing_damage](https://github.com/flutter/flutter/issues/110231)).
