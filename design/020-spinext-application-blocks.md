# 020 — Spinext: application-shaped measurements (damage counts, dense text, a first heavy frame, a game-shaped frame)
Status: Approved (2026-12-21)
Answers: study A proposals 1, 3 and 5; study B proposals 1 and 4 and the
measurements of 3; study C proposal 1 less zoom, level crossings and new paths
(D-94); measures for OQ-45. Raises OQ-46, OQ-47.

## Summary

**One count command and five opt-in block groups are added to
`spinext-timing`, cheapest first: counts on the CPU (damage; text placement),
dense text beside Vello's glyph runs and glyph atlas, a paced "first heavy
frame after light ones" block, and a game-shaped frame. Nothing in
`spinext-core`, `-cpu`, `-simd`, `-metal` or `-retain` changes and no hook is
added. No crate is downloaded and no asset added. Nothing opens a window or
takes the foreground. No group is in a default set, in
`spinext/scripts/check.sh` or in the corpus. The code sits behind a cargo
feature, as `baselines` does, so the default check gains about 2 s (Q9).**

| Part | Measures | Decides | Predicted (refuters in Predictions) |
|---|---|---|---|
| Counts: damage | per step: own, inherited and leftover tiles, and the keys left in them after the opaque skip; a CPU copy a tile (a GPU copy a tile, study A's missing figure, stays missing) | heal or copy, in µs a step; whether a subtree pixel cache is worth a design for this desktop | leftover 0 in the median step of six recordings, one list row on `highlight` |
| Counts: text | at 16 sizes and 1, 2, 4 phases: the pixel difference from exact placement, relative and absolute; rasters and bytes held; glyph rasters summed against the line's, every line | phases per size in a glyph pool and what they save; whether a concatenate-rasters operation is exact; where a bitmap cell is smaller than a raster | 2 phases from 28 px and 1 from 56 px by the relative criterion; 4 at every size by the absolute |
| `text`, `text-baselines` | full, retained, typing and three scroll frames at 2,000 to 32,000 glyphs, 14 and 28 px; Vello's renderers on the same pages, each beside its like | bitmap glyph cache against raster cache; Glyph against Line; the scroll policy; rasters against a renderer-side pixel cache | Glyph less Line 50 to 100 ns a glyph |
| `first-heavy` | a heavy frame after 1, 10, 30 light frames at 120 and 60 Hz, against itself back to back, after 10 ms of GPU load, and after 10 ms of spinning | whether a keep-alive load is worth a design (OQ-45) | paced over back to back 2 to 3.5 |
| `game` | five scrolled layers, 500 shared instances, 8 characters of 91 rotating fills; 1080p and 4K; four layer policies; a unit of opaque hills | whether study C's cost model holds on a frame of about its assumed counts (a real game's counts stay open); whether the layer-image hybrid and a phase cache are needed for speed there | 1080p steady 3.4 to 4.5 ms |

## Terms

- **em**: the font's design square; text "at 14 px" has an em of 14 pixels.
- **Phase**: the fraction of a glyph's pen position, rounded to 1/P pixel. A
  raster sits on whole pixels, so a glyph needs a raster per phase; the pen
  is off by at most 1/(2P) pixel at every size. P = 4 today (`GLYPH_PHASES`).
- **Glyph, Line**: a fill per (glyph, phase), placed many times; or a fill per
  line of text (`spinext-testkit`'s `Granularity`).
- **Own, inherited, leftover**: the tiles a frame damages; those the K − 1
  frames before it damaged, which an image of a K-image swapchain lacks;
  inherited less own. **Heal**: the frame renders the leftover too, from its
  rasters, instead of copying those tiles from a newer image.
- **Depth**: keys (instance, tile pairs) left in a 16 × 16 tile after the
  opaque skip (R41).
- **snap, phase, remade**: content scrolled by a fraction of a pixel is drawn
  at the nearest whole pixel; from rasters kept per quarter pixel; or again.
- **b2b, paced**: frames back to back, judged; at a display's period, reported
  and not judged (D-44). [R] read, [M] measured and committed, [I] inferred.
  **°** marks a threshold this design sets; every other is a study's, cited.

## Context

D-94's studies (`research/app-damage-swapchain.md`, A;
`research/app-ui-framework-text.md`, B; `research/app-side-scroller.md`, C)
each end in a measurement. Their figures are inferred from frames that are not
the application's: the desktop scene has 2,223 glyph instances where a dense
editor has 20,000; no game-shaped scene has been drawn; the GPU's slow start
was seen on flushes, not on the frames OQ-45 names (FS4,
`research/spinext-gpu-scaling-followup.md` section 1). They were made before
the atomics change n1 in `spinext` (`62df863`): a row holding a rasterize
flush may read up to 0.3 ms under its figure [I]; the refuting figures stand.

## Goals / Non-goals

Goals: each study proposal above as a measurement with its prediction and
refuting figure; built from what the tree holds; opt-in.

Non-goals: any renderer change; a glyph pool, phase cache, pixel cache,
keep-alive load or compositor (each waits on these results), a compositor
that moves a layer without copying it included; zoom, level crossings and
new paths in the game frame (`bench-second` and design/018's blocks measure
them); shaping; a judged verdict between two blocks of one build (OQ-46) or
on how text looks (OQ-47).

## Design

### 1. What is added

**Conclusion:** five groups, each selected only by `--blocks <group>` or by a
unit's name (a unit carries its surface size; `--size` does not apply). `Unit`
gains five variants, each with a `*_UNITS` constant, a `--blocks` arm and a
place in `unit_by_name` (`run.rs`).

| Group | Variant, constant | Units | File under `workloads/` |
|---|---|---|---|
| `tile-copy` | `Unit::TileCopy`, `TILE_COPY_UNITS` | `tile-copy` | `app_counts.rs` |
| `text` | `Unit::Text(&'static str)`, `TEXT_UNITS` | `text:2k-1280x800`, `text:8k-1920x1080`, `text:32k-3840x2160`, `text:8k@28-3840x2160` | `app_text.rs` |
| `text-baselines` | `Unit::TextBaselines(..)`, `TEXT_BASELINES_UNITS` | `text-baselines:` and the same four | `app_text_baselines.rs`, also under `baselines` |
| `first-heavy` | `Unit::FirstHeavy(..)`, `FIRST_HEAVY_UNITS` | `first-heavy:glyph-1280x800`, `first-heavy:tiger-2048x2048`, `first-heavy:paris-move-1280x800` | `first_heavy.rs` |
| `game` | `Unit::Game(..)`, `GAME_UNITS` | `game:1920x1080`, `game:3840x2160`, `game:hills-1920x1080` (Q4) | `game.rs` |

- **Opt-in, offscreen.** No default set, `PACED_UNITS` included, names a new
  unit, and a test asserts it. The groups are run by `run` and `compare`, the
  counts by `spinext-timing app-counts <damage|text|ratios> --out DIR`, CPU
  only as `flat-counts`; never by `app`. `metal` and the Vello renderers
  render offscreen, with no window (`workloads/baselines.rs` 20-22).
- **Behind the feature `app-blocks`** (section 8): the workload modules and
  `app-counts`. Without it a new unit's name is an error, as a `baselines`
  unit's is (`workloads/host.rs` 787-790); `text-baselines` needs both.
- **The base, and the GPU row.** a1 to a3 branch from `spinext`. The timed
  groups (a4 on) branch from a `spinext` that holds design/019's f0 (in build
  on `spinext-019`) and wait for it: every `metal` block here reports
  `gpu_flush` and `gpu_frame` = `gpu_cb_plain` + `gpu_flush` (019 section 8),
  never `gpu_cb_plain` alone, which loses the early chains once 019's f2 is
  in. Early flushes stay at the renderer's default, as an application gets
  them. The committed runs are made on one build, after 019's f3 is merged
  or dropped.
- Rows are in µs; a b2b block takes `b2b_samples` samples; counts are items.
  `Params` gains `rotation: usize`, the runs already in the output directory
  (the value `rotated` takes), read by the new groups only (section 7) and
  not written into the `params` item (`run.rs` 815-834), so no existing
  table's header changes.

### 2. The counts

**`app-counts damage [--s2 FILE]`.** The nine 1280 × 800 S2 recordings (idle,
typing, scroll, scroll_eased, scroll_fractional, drag, fade, highlight, mixed:
30 frames, seed 1, three windows, density 1, Noto Sans from the corpus) at
Glyph, Line and Paragraph, restated with `MultiApp::record` from the example
that defines them (`spinext-cpu/examples/measure.rs` 183-293). With O_f the
16 × 16 tiles frame f's damage touches and K the swapchain's images (2 and
3): inherited I_f = O_(f−1) ∪ ... ∪ O_(f−K+1), leftover I_f − O_f. Keys a
tile come from the staged model over the whole surface
(`spinext-metal/examples/stage_timing.rs` 531-590): `place_solid`,
`sort_packed`, `segment_packed` (before the skip), `segment_solid` (after).

- `DIR/damage.tsv`, a row a frame: `recording`, `granularity`, `frame`,
  `startup` (1 for frames 0 to 2, left out of summaries: frame 0 damages the
  surface), `own_tiles`, `inh2`, `left2`, `inh3`, `left3`, `keys_own`,
  `keys_own_skip` (what the skip saves inside damage), `keys_left2_skip`,
  `keys_left3_skip` (what a heal composites).
- `DIR/depth.tsv`, frames 0, 15 and 29: `region` (`surface`, `window0` to
  `window2`), `tiles`, `keys`, `keys_skip`, `max_skip`, `hist_skip`
  (`keys:tiles,...`). Windows come from a new testkit accessor,
  `MultiApp::window_rects(&self) -> Vec<Rect>` (bottom to top).
- `DIR/damage-summary.tsv`, a row a recording and granularity: median and
  maximum of `own_tiles`, `left2`, `left3`, `keys_left2_skip`,
  `keys_left3_skip`; the share of steps with `left2` of 0, at most 7, over 50.
- With `--s2 FILE`, each frame's instances, damaged pixels and `own_tiles`
  must equal the file's (`d_tiles` at tile 16), else exit 1.

**The two costs.** A step's heal is `left{K}` × 0.26 to 0.28 µs a tile [M,
study A section 1: place and composite, an older build], with
`keys_left{K}_skip` beside it to show whether the leftover tiles are of
ordinary depth; its CPU copy is `left{K}` × `tile-copy`'s ns a tile. A GPU
copy (study A: 2.7 to 9 ns a tile and a pass of 4.9 µs) is not measured: none
exists over a tile list, and one would be a new GPU code path.

**`tile-copy`.** Blocks `tile-copy/{T} tiles; cpu; b2b warm`, T = 8, 64, 512,
4000: T tiles of a seeded order copied between two 1280 × 800 `Target`s, 16
rows of 64 bytes each (the loop of `stages.rs` 705-715); row `copy_wall`.

**`app-counts text`**, on `cpu`, with section 3's page at 4096 × 2048, as many
lines as fit, for each em of 10, 12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64,
96, 128, 192, 256 px (line height ⌈1.43 em⌉):

- `DIR/quality.tsv`: the frames at `Glyph { phases: 1 }`, `2`, `4` and at
  `Line`, each against the `Exact` frame: `em`, `variant`, `instances`,
  `ink_px` (exact pixels below 255), `diff_px`, `over_8`, `over_32` (pixels
  differing by more than 8, 32 levels), `max_diff`, `sum_abs`, `rel`
  (`sum_abs` over the exact frame's Σ (255 − value)), `pen_max`, `pen_mean`
  (px), `pen_mean_em`; and what the variant holds: `rasters`, `raster_bytes`
  (Σ `RasterBytes::size` from each raster's `raster_value`), `cell_bytes` (Σ
  width × height of each raster's pixel box: an 8-bit atlas's cells).
- **Two criteria, both reported** (Q2 picks the one a pool is designed to).
  *Relative:* P phases suffice from the smallest em at and above which `rel`
  stays at or under `rel` of P = 4 at 14 px, today's setting. *Absolute:* P
  phases suffice at an em where `over_32` a glyph instance is at or under
  that of P = 4 at 14 px, which is near 0 by construction (a shift of 1/8 px
  moves a one-edge pixel by at most 32 levels): in effect, no pixel more than
  32 levels from exact. Beside both: the rasters and bytes P = 2 and P = 1
  save at that em.
- `DIR/concat.tsv`, a row an em, `Glyph { phases: 4 }` against `Line` on the
  same page: for each line, the `raster_value` of each glyph instance's
  raster, `translated` to its place and summed (`+=`), against the
  `raster_value` of the line's fill: `lines`, `lines_equal`, `instances`,
  `instances_differing`, `entries_differing`, `first_differing` (line, glyph,
  phase); and the cost side: `line_entries`, `instance_entries` (Σ over
  placed instances: what a concatenation copies), `shared_px` (pixels two or
  more instances reach: what it must merge). **Exact** means `lines_equal` =
  `lines` at every em.

### 3. The text page and the `text` blocks

**Conclusion:** a page of body text, generated in `spinext-testkit` (test
support, outside the renderer crates), drawn by six frame kinds at two
granularities. A new public module on `multiapp`'s `GlyphSet`, `wrap` and
`prose` (the last made `pub(crate)`); `multiapp/text.rs`'s `Glyph` gains `id:
u16`, the face's glyph index that `from_font` drops today (0 when synthetic).

```rust
// spinext-testkit/src/textpage.rs
pub struct PageConfig {
    pub size: SurfaceSize,
    pub em_px: f64,            // pixels per em
    pub line_height: i32,      // pixels from baseline to baseline
    pub margin: i32,           // left, right and top, pixels
    pub glyphs: Option<usize>, // L drawn lines: the fewest holding this
                               // many; None: as many as fit
    pub extra_lines: usize,    // lines of text beyond L, to scroll into
    pub text: TextSource,      // multiapp's; Font for glyph ids
    pub seed: u64,
}
pub enum Placement {
    Glyph { phases: u8 }, // 1, 2 or 4: a fill per (glyph, x phase)
    Line,                 // a fill per line; pens rounded to 1/4 px
    Exact,                // a fill per line; pens not rounded
}
pub struct RunGlyph { pub id: u16, pub ch: char, pub x: f64 } // exact pen
pub struct RunLine { pub baseline: f64, pub glyphs: Vec<RunGlyph> }
impl TextPage {
    pub fn new(config: PageConfig) -> Result<TextPage, FontError>; // lays out
    pub fn lines(&self) -> usize; // L
    /// The L drawn lines and the y to subtract from their baselines.
    pub fn runs(&self, scroll: f64) -> (&[RunLine], f64);
    /// Lines floor(scroll / line_height) .. + L, black on a white rectangle;
    /// scroll's fraction rounded to 1/y_phases px (1 or 4), a fill per y phase.
    pub fn scene(&mut self, p: Placement, scroll: f64, y_phases: u8)
        -> (SceneDesc, Vec<InstanceKey>);
    pub fn set_typed(&mut self, on: bool); // the last drawn line's last glyph
    pub fn pen_error(&self, p: Placement) -> (f64, f64); // max, mean; px
}
```

The units' pages: em 14 px, line height 20, margin 20 (`multiapp`'s body
style), `glyphs` 2,000, 8,000 and 32,000 (study B's densities); `8k@28` has em
28 and line height 40 (14 pt text at display scale 2); `extra_lines` 64, seed
1, Noto Sans from the corpus (an error without it, as `typing`). Blocks:
`text/{unit}/{glyph|line} {kind}; {metal in place|metal|simd}; b2b warm`; f is
the frame's number, tri(f) the triangle wave 0, 1, ..., 64, 63, ..., 0, ...:

| Kind | Frame f | Rasters |
|---|---|---|
| `full` | scroll 0 | every fill prepared (`spinext_core::prepare`), rasterized, released after the frame |
| `retained` | scroll 0 | made at set-up |
| `typing` | `set_typed(f odd)`; damage `keyed_damage` of the two frames | a fill the last frame lacked is prepared and rasterized; a raster the frame does not use is released |
| `scroll` | scroll `line_height` · tri(f): one line enters a frame | as `typing` |
| `scroll-kept` | scroll (`line_height` + 0.25) · tri(f), `y_phases` 4 | as `typing`, but a raster is released only when its line, or its (glyph, x phase), leaves the page: up to four y phases are held |
| `scroll-blit` | `scroll`'s frames through `Renderer::render()` into the block's `Target`: first the drawn lines' rows are moved one line height inside the target (`Target::as_bytes_mut`), then the frame is rendered over two strips: the slot the entering line takes (widened to its instances' bounds) and the first kept slot at the other end, which the move filled with ink of the leaving line that reached into it | as `scroll` |

- `scroll` is also the snapped policy's frame, and `full` a fractional scroll
  with nothing kept. `scroll-blit` is a pixel cache kept by the renderer's
  caller: R44 leaves every pixel outside the damage, a whole-pixel move is
  exact, and the page is one opaque layer, so its frames must equal
  `scroll`'s byte for byte. No renderer change. Rows `blit_wall` (the move)
  and `strips_wall` (the two strips' render); item `image_bytes` (4 W H).
  The move is a CPU copy of the page, 33 MB at 3840 × 2160, which a cache
  kept by a GPU renderer would not make: the kind is read on `simd`, and on
  `metal` `strips_wall` is the floor a GPU-side move approaches.
- `metal` runs all six (`scroll-blit` with the copy back, the rest in place);
  `simd` runs `full`, `retained`, `scroll` and `scroll-blit`: 20 blocks a unit.
- **The timed span** holds no layout. Inside: `build_wall`, the frame's
  instance list assembled from the laid-out lines and the held rasters
  (`scene`, `SceneDesc::to_frame`); `prepare_wall`, new fills prepared; the
  render to completion; releases. Rows: `frame_wall`, `frame_cpu`,
  `build_wall`, `prepare_wall`, and on `metal` `gpu_flush`, `gpu_frame`.
  Items: `instances`, `fills`, `rasters_held`, `raster_bytes` (Σ
  `Intermediates::bytes`), `rasters_made` (a frame), `candidates`
  (`key_log()`), `keys_skipped`.
- **Slopes a glyph** are read on `frame_cpu`, and on Glyph less Line within a
  unit: `frame_wall` across units also carries 4,000 to 32,400 tiles.
- Before timing, a kind's first frame equals `cpu`'s byte for byte
  (`check_equal`) and its next three `simd`'s, as `frame-gpuflat-metal`.

### 4. Vello's glyph runs and atlas

**Conclusion:** five renderers draw the same page from `TextPage::runs`,
behind the feature `baselines`, the one place Vello types are allowed (D-18).
Blocks `text-baselines/{unit}/{renderer}-{frame}`, rows `frame_wall` and
`frame_cpu` as `baselines`, whose timed span this is (`baselines.rs` 73-77):
the renderer's scene built from the laid-out runs and rendered to completion;
no layout. `frame_cpu` is the measuring thread's: `vello_cpu-t8` is read on
`frame_wall`.

| Renderer | Call (Vello at 9f56470) |
|---|---|
| `vello` | `Scene::draw_glyphs` (`vello/src/scene.rs:455`), `.font_size`, `.hint(false)`, `.draw` |
| `vello_hybrid`, `vello_hybrid-atlas` | `Scene::glyph_run` (`sparse_strips/vello_hybrid/src/scene.rs:753`), `.atlas_cache(false\|true)` (`glifo/src/glyph.rs:945`), `.hint(false)`, `.fill_glyphs` |
| `vello_cpu-t8`, `vello_cpu-t8-atlas` | `RenderContext::glyph_run` (`sparse_strips/vello_cpu/src/render.rs:445`), the same builder |

Frames: `full` (scroll 0, the scene built anew; an atlas stays warm, its
entries ageing out after 64 unused frames, `glifo/src/atlas/cache.rs` 64-69)
and, for `vello_hybrid-atlas` only, `scroll-frac` (`scroll-kept`'s positions).
A renderer that keeps only an atlas draws a scrolled page as it draws `full`,
so there is no other scroll row. **Each row stands beside its like, and a
ratio is read only within a pair:**

| Vello row | Spinext row beside it | What both keep |
|---|---|---|
| `vello-full`, `vello_hybrid-full` | Glyph and Line `full`, `metal` | nothing |
| `vello_hybrid-atlas-full` | Glyph `retained` and Glyph `scroll`, `metal` | a warm glyph cache |
| `vello_hybrid-atlas-scroll-frac` | Glyph `scroll-kept`, `metal` | the cache, at a quarter-pixel y each frame |
| `vello_cpu-t8-full` | Glyph and Line `full`, `simd` | nothing; CPU |
| `vello_cpu-t8-atlas-full` | Glyph `retained`, `simd` | a warm glyph cache; CPU |

Each atlas row is also read over its own renderer's `full`: what a bitmap
cache buys, apart from what differs between renderers. The one reading across
pairs is study B's claim that a retained scroll is 3.5 to 11 times cheaper
than a frame that keeps nothing (Glyph `scroll` against `vello-full` and
`vello_hybrid-full`); it enters no rule.

- **No download [R].** The atlas is off by default in both glyph runs and
  the builder turns it on. `vello_cpu` needs `features = ["text"]`
  (`sparse_strips/vello_cpu/Cargo.toml:48`), which pulls `glifo`, a package
  of the checkout already locked. By reading: a0 builds it offline first.
- The atlas is "highly experimental" by its own comment
  (`glifo/src/glyph.rs:943`), and its rows say so; it keys 4 subpixel buckets
  across and caches up to 128 px an em (`glifo/src/atlas/key.rs:24`,
  `cache.rs:69`).
- **The check a wrong page cannot pass.** Each renderer's `full` frame is
  compared with `cpu`'s `Exact` frame, whose pens are the runs': its `rel`
  (section 2) must be at most twice° that of `Glyph { phases: 4 }` on the
  page, else the block stops. A blank frame has `rel` 1 and a page a line off
  about 2. `scroll-frac`'s `rel` is an item, not a stop.

### 5. `first-heavy`

**Conclusion:** a paced block is a cycle of N light frames and one heavy
one, whose rows stand beside the same frame back to back and after a load.

| Unit | Heavy frame | Light frame |
|---|---|---|
| `glyph-1280x800` | step 15 of S2's typing recording at Glyph, rendered in place over the whole surface; no new raster (study A's test) | the same frame over the step's damage |
| `paris-move-1280x800` | `bench-second`'s move frame: rasters kept, whole-pixel offsets, the whole surface, no chain ahead of its passes (OQ-45's case; 4.4 ms b2b [M, g7], 2.9 ms of it GPU) | the last heavy frame's `Frame` rendered in place over the 64 × 64 px at the surface's centre |
| `tiger-2048x2048` | `bench-second`'s zoom frame: its two views in turn, every raster new; a frame with chains, which 019 starts early | as Paris |

Paris's zoom frame is not a unit: its b2b frame is already slow (its flush
13.6 ms in a frame against 7.3 staged, FS4); 019's `bench-paced` paces it.

Blocks: `first-heavy/{unit}/b2b` (`Pace::B2b`, heavy frames only);
`first-heavy/{unit}/after {N} light; paced {8.33|16.7} ms` for N = 1, 10, 30
(`Pace::Paced { period_ns: 8_333_333 | 16_666_667, warmup }`, `warmup` the
smallest multiple of N + 1 at or over 30, since the GPU takes about ten frames
to settle; 31 · (N + 1) timed frames); and two more at N = 30 and 8.33 ms,
which stand for the unit: `...; warm`, where the heavy slot first runs
`GpuProbe::run(WorkFactor::Four)` on its own queue for 10 ms, and `...; spin`,
where it spins the thread for 10 ms with no GPU work (the control: the load
also keeps the thread awake). Rows by slot: `light_wall`, `light_gpu`;
`heavy_wall`, `heavy_cpu`, `heavy_prepare`, `heavy_gpu` (the frame's
`gpu_frame`), `warm_wall`. The `period_ns` item makes `compare` mark the paced
rows `paced`. A probe slot (one in 30) takes a slot, not a frame of the cycle.
Pixel checks before timing are `typing`'s and `bench-second`'s.

### 6. `game`

**Conclusion:** the frame is driven on `FlatRenderer` directly, as
`frame-gpuflat-metal` is (`workloads/flat_metal/gpuflat.rs`): paths uploaded
once (`upload_flat`), placed each frame (`place_figures`, `validate_placed`),
`rasterize_placed_all`, `render_in_place` over the whole surface, `wait()`.
The block holds the layers' raster ids: the retention layer's retirement of
what a frame did not request is the policy under test.

The scene is the Tiger's 182 fills in paint order (`load_unit`'s scene, 200 ×
200 units; its fills average about 1,000 pieces, as study C assumes). W × H is
the surface, s = H / 1080; a path is flattened at the smallest power of two at
or above its scale (design/017's level). Back to front:

| Part | Content | Moves |
|---|---|---|
| sky | one opaque rectangle | never |
| layers 1 to 5 | whole Tigers of height g_k H, g = 0.40, 0.45, 0.50, 0.55, 0.60, standing on the surface's bottom edge, side by side at a pitch of ⌈g_k H⌉ px (one Tiger width, so a layer spans the view), layer k starting at −⌊0.2 k g_k H⌋; one raster set a layer, shared by its copies | x less 0.1, 0.2, 0.3, 0.5, 0.7 of the camera |
| playfield | 500 instances of 20 rasters (fills 0, 9, ..., 171 at Tiger height 0.25 H): instance i is raster i mod 20 at x = (i mod 50)⌊W/50⌋, y = ⌊i/50⌋⌊H/10⌋ | x less the camera, modulo W |
| characters | 8, each the 91 even-numbered fills at Tiger height 200 s, centred at ((c + 0.5) W/8, 0.75 H) | rotated about its centre by 0.2 sin(2π(f + 2c)/16) rad: 728 fills placed and rasterized every frame, released after it |

The camera is at step · tri(f) px. Policies, each a block
`game/{unit}/{policy}; metal in place; {b2b warm|paced 16.7 ms|paced 8.33
ms}` (paced: `paced_frames` frames after `paced_warmup`; `snap`: b2b only; 10
blocks a unit):

| Policy | Step | Layers and playfield |
|---|---|---|
| `whole` | 10 px: every offset whole | instances move; nothing rasterized |
| `snap` | 2.5 px | offsets rounded to whole pixels; item `snap_diff_px`, pixels differing from `remade`'s frame |
| `phase` | 2.5 px: offsets are exact quarters | a raster set per phase used (up to 4), made at set-up; instances pick the frame's set |
| `remade` | 2.5 px | every layer placed at its offset and rasterized each frame, the last frame's released |

Rows: `frame_wall`, `frame_cpu`, `prepare_wall` (placing), `gpu_flush`,
`gpu_frame`. Items: `fills_in_view`, `instances`, `pieces_bound` (Σ
`PlacedBounds` pieces of a frame's new rasters), `candidates`, `keys_skipped`,
`chains` (`flush_log()`), `rasters_held`, `raster_bytes`, `phases_held`.
Before timing: `whole`'s and `remade`'s first two frames equal `simd`'s of the
same fills (`place`, `transform_flat`), and `phase`'s equal `remade`'s, byte
for byte. Estimated [I], at 1080p: 910 layer rasters in about 4,000 instances,
about 0.6 M pieces remade a frame and 200 k candidates (study C assumes 600
fills, 0.84 M, 168 k), 164 k to 180 k character pieces. The block tests study
C's cost model at the counts it prints; it is not a game's scene.

**`game:hills-1920x1080`** (Q4) replaces the five Tiger layers by five opaque
polygons made in code: layer k is the area under y = H (b_k − 0.08
(sin(2πx/λ_k) + 0.5 sin(5.4πx/λ_k))), sampled every 16 px over 2 W, with b =
0.35, 0.45, 0.55, 0.65, 0.75 and λ = 0.9, 0.7, 0.5, 0.4, 0.3 of W, five opaque
greens; the rest as above. The sky and hills cover 3.25 surfaces of 8,160
tiles, about 26,500 keys, of which one a tile survives the skip [I].

### 7. Running, judging, committing

- **Runs**, on one build with both features: `compare BIN BIN --runs 8
  --timeout-s 900 --blocks <groups>`, the binary against itself as
  `vello-scenes` was (16 runs a row), once each for `tile-copy`,
  `text,text-baselines` (one comparison, so that a Vello row and its pair
  are in the same run; about 6 minutes a child, over the default 300 s),
  `first-heavy` and `game`. About 11 minutes a run in all, set-up frames
  included [I]: about 3 hours, alone on the GPU.
- **A ratio between two blocks is taken per run.** `compare` judges a row
  against itself; it cannot bound a bias between two blocks that every run
  shares, and blocks of a unit run in a fixed order today. So `app-counts
  ratios --data DIR --out DIR` reads both sides' local `samples.tsv`, takes
  each row's median per run and, for a fixed list of pairs, writes
  `ratios.tsv`: pair, row, runs, and the median, quartiles and range of the
  per-run ratios; statistics only, its header carrying each side's samples
  SHA-256 and size as `compare.tsv`'s does (D-47). The pairs: Glyph over
  Line of a kind and unit; section 4's pairs, and each atlas row over its
  renderer's `full`; `scroll-kept` and `scroll-blit` over `scroll`
  (`frame_wall`; on `metal` also `strips_wall`); `phase` over `snap`; the
  hills unit's `whole` over `game:1920x1080`'s; paced `heavy_*` over b2b;
  `warm` and `spin` over paced. A unit of these groups runs its blocks in
  the listed order when `rotation` is even and reversed when odd; units
  already rotate by run. A threshold is met when the quartiles lie beyond
  it; `compare` judges nothing here but drift; paced ratios are reported,
  not judged (D-44).
- **Committed:** `runs.tsv`, `summary.tsv`, `compare.tsv` and `ratios.tsv`
  under `spinext/reports/data/app-{tile-copy,text,first-heavy,game}/`, count
  tables under `.../app-counts/`; never samples (D-46), no process name (D-41).

### 8. The test cycle

**Conclusion:** the new code in `spinext-timing` is compiled only under a
cargo feature, `app-blocks`, off by default as `baselines` is (Q9). The
default check gains about 2 s: `textpage` and its tests in the testkit
(about 600 lines), and the `Unit` variants, names and `--blocks` arms with
the test that no default set names them. No new test executable, no change
to `check.sh`, no file under `spinext/corpus`, no corpus exception.

- **Always compiled, it would cost 11 to 13 s a full check:** 5,000 to 6,000
  lines [I: in the tree a count command is 1,229, a frame kind 738, a paced
  group 531 to 903], so 4 to 6 s of build [I, 32,000 lines in 22 to 35 s],
  and 7 s of tests.
- **When asked,** `FEATURES=app-blocks spinext/scripts/check.sh full` (a6:
  `app-blocks,baselines`) runs clippy and the tests on the feature build,
  under the GPU lock, by the script's existing switch. Each step's check
  sets it, as does the check before a committed run.
- Tests are unit tests in their modules, on small surfaces, calling the
  blocks' frame and count functions; only a7 runs a host block (period 1 ms,
  N = 1, two cycles). Seconds under the feature: a1 0.7, a2 1.3, a3 0.3, a4
  1.0, a5 1.0, a6 0.5, a7 1.0, a8 0.7, a9 0.5.

## Steps

Each built step follows a test step by a different agent (D-19), on a branch
off `spinext` (a4 on: with 019's f0), merged after approval (D-83 item 3);
a0 and a10 have no test step. Cheapest first. "Run" is a one-off check the
step's report records; the rest are tests under `FEATURES` (section 8).

| Step | Builds | Must pass |
|---|---|---|
| a0 | the feature `app-blocks`; `features = ["text"]` on the optional `vello_cpu` dependency | run: `cargo build --offline --locked -p spinext-timing --features app-blocks,baselines`; a failure returns Q1 to the owner |
| a1 | `app-counts damage`, `window_rects`, `tile-copy` | run: the `--s2` check on all 27 recordings; hand-made frames give the tile sets and keys worked by hand |
| a2 | `textpage`, glyph ids; `app-counts text` | `Glyph { 4 }` and `Line` pens equal `multiapp`'s `layout`; `Exact` against itself differs nowhere; pen error at most 1/(2P) px; a joined fill equals its parts' sum |
| a3 | `Params::rotation`; `app-counts ratios` | the per-run ratios and quartiles of a hand-made samples file; both checksums in the header; `rotation` absent from the `params` item |
| a4 | `text`: `full`, `retained`, `typing` | frames equal `cpu`'s; `rasters_made` is 0 for `retained`, 0 for Glyph `typing` once a glyph and phase is held, 1 for Line `typing`, every fill for `full` |
| a5 | `text`: `scroll`, `scroll-kept`, `scroll-blit` | frames equal `cpu`'s; `scroll-blit`'s equal `scroll`'s; `rasters_made` 1 for Line `scroll`; at most four y phases a line or glyph |
| a6 | group `text-baselines` | section 4's check; a blank frame and a page one line off fail it |
| a7 | group `first-heavy` | one heavy slot a cycle, its damage the surface, the light slots' the small one; `heavy_*` rows only on it; `warm_wall` at least 10 ms; Tiger's heavy frame makes every raster; paced rows marked `paced` |
| a8 | `game`: the Tiger and hills scenes, `whole`, `remade` | section 6's equalities with `simd`; `whole` rasterizes 728 fills a frame; offsets as the table |
| a9 | `game`: `snap`, `phase`, the paced blocks | `phase` equals `remade`; `phase` rasterizes 728 fills a frame and holds at most four sets a layer |
| a10 | report `spinext/reports/app-blocks.md`: every prediction against its row; the decisions below as recommendations; `plan/` updated | |

## Predictions

| Part | Figure | False if |
|---|---|---|
| damage | median `left2`: 0 on idle, scroll, scroll_eased, scroll_fractional, fade; at most 7 on typing, mixed; 110 to 150 on highlight (the row the highlight left: own damage is 296 tiles, two rows [M, `frames.tsv`]); 0 on drag, with a column or row of about 37 tiles in about 30% of steps [I]. `left3` about twice | a median over 7 where 0 or 7 is given; highlight outside 80 to 190° |
| damage | heal less CPU copy: 30 to 40 µs on highlight at two images, about twice that at three (the one case near 45 µs); under 10 µs in every other recording's median step [I] | another recording over 45 µs |
| damage | depth: mean `keys_skip` at most 4.2 on the surface [M: 16,971 keys over 4,000 tiles before the skip] and at most 5 on each window [I] | a window's mean over 10 (study A section 6) |
| `tile-copy` | 17 to 28 ns a tile at 4,000 tiles [I, the copy back's 0.07 to 0.11 ms] | over 60 ns° |
| quality | relative: `rel` falls as 1/(P · em), so 2 phases from 28 px, 1 from 56 px [I] | `rel` of P = 2 at 32 px, or of P = 1 at 64 px, still over P = 4's at 14 px |
| quality | absolute: P = 2 and P = 1 fail at every em; `max_diff` near 64 and 128 levels at every em [I] | P = 2 passes at an em of 28 px or more |
| quality | `rasters` and `raster_bytes` fall with P (to about a half and a quarter); `raster_bytes` passes under `cell_bytes` at about 80 px [I, study B Summary] | the crossing outside 48 to 128 px° |
| concat | exact: `lines_equal` = `lines` at every em (study B section 4: inequality "rare, uncounted") | any unequal line: reported as a rate with `first_differing` |
| `text` | Glyph `retained` on `metal`: `frame_cpu` rises 20 to 35 ns a glyph from 2k to 32k [M at 2,223] | over 60 ns° |
| `text` | Glyph less Line, `retained` and `scroll`: 50 to 100 ns a glyph, so over 5% from 8k up [I] | within 5% at 32k (study B section 4) |
| `text` | `typing`: Line rises only with the line's width (1,240, 1,880, 3,800 px of text); Glyph its 2k value plus the `retained` slope times the glyphs added, 0.6 to 1.05 ms more at 32k: the frame tables follow instances, and damage does not cut them (study A section 1) [M at 2,223: 494 to 516 and 451 to 533 µs] | Line over 1.25 times° its 2k value at 8k or twice° at 32k; Glyph's rise under half the slope's |
| `text` | `full`: Line over Glyph at least 3 at 32k [I: distinct glyph fills are bounded, lines are not] | under 1.5° |
| `text` | `scroll-blit` over `scroll` on `simd` at least 0.5 [I, study B "Choice": a pixel cache saves at most half a scroll frame] | under 0.5 |
| baselines | across pairs: Glyph `scroll` under a third of `vello-full` and `vello_hybrid-full` at 8k [I, study B: 3.5 to 11 times]. The atlas rows against their pairs have no study figure: reported | over a half° |
| baselines | a glyph raster 0.6 to 0.75 KB at 14 px (`RasterBytes::size`: entries, row starts, header) against a cell of 0.15 KB [I, study B section 2] | `cell_bytes` a raster over 0.3 KB° |
| `first-heavy` | N = 30, paced over b2b: `heavy_wall` 2.5 to 3.5 on `glyph` [M: 2.86 to 3.40 against 0.98 to 1.12 ms]; `heavy_gpu` 2 to 3.3 on Paris's move [I, study A section 5: 2.9 to about 9.5 ms], its `heavy_wall` over the period at 8.33 ms; `heavy_gpu` 2 to 3 on Tiger [I, FS4: its flush 1.59 against 4.3 to 4.4 ms] | under 1.5°, 1.3°, 1.3°; Paris's frame inside the period |
| `first-heavy` | `warm`: `heavy_wall` under 0.6 of the paced row's [I, FS4: a flush 7.5 against 13.6 ms]; `spin` at least 0.9 of it; N = 1 within 1.3 times N = 30 | `warm` over 0.8°; `spin` under 0.8° |
| `game` | 1080p `whole`: b2b 3.4 to 4.5 ms; paced 16.7 ms, 7 to 12 | over 6; over 14 (study C proposal 1) |
| `game` | 1080p `remade`: b2b 5.7 to 7.8; `phase` within 5% of `snap` (one camera, nothing rasterized) | `remade` paced over 16.7; `phase` over 1.1° of `snap` |
| `game` | 4K `whole`: b2b 8.7 to 10.5; `remade` 13.4 to 16.2 | `whole` under 8.3 (4K at 120 Hz then fits) or over 16.7 |
| `game` | hills: `keys_skipped` at least 15,000 of the 26,500 keys of sky and hills; `whole` b2b at most the Tiger unit's [I] | `keys_skipped` under 13,000, or `whole` over 1.25 times° Tiger's: the skip does not carry large opaque layers, and study C's backdrop figure is too low |

The game's figures are study C's for its assumed counts; the report recomputes
its section 2 model on the block's items (passes 0.25 ms and 10 to 14 ns a
candidate; a chain 0.35 to 0.45 ms and 2.5 to 3.0 ns a piece; 0.4 to 0.6 µs a
placed fill; 0.25 to 0.3 ms of wall beyond), and the model is false outside
0.75 to 1.33° times its range. A result that straddles a threshold is run once
more and read alone, as design/019.

**What each result decides** (a10 recommends; the owner decides):

| Decision | Rule |
|---|---|
| Heal or copy | a copy is worth a design only for a recording whose median step's heal less its copy is over 45 µs°, a tenth of a typing step's 0.45 ms [M, study A section 1]; else heal always |
| Subtree pixel cache | worth a design for this desktop only if a window's depth passes 10 |
| Glyph pool phases | the phase count per size under Q2's criterion, with the bytes it saves |
| Bitmap glyph cache | worth a design for a size (14 or 28 px) if an atlas `full` row is at least 1.25 times° faster than Glyph `retained` beside it (`frame_wall`), on `metal` or on `simd`; the atlas row over its own renderer's `full` says how much of that the cache buys; `cell_bytes` against `raster_bytes` gives the sizes between and beyond |
| Concatenation | worth a design only if Line beats Glyph by over 5% at 8k or more (`retained` and `scroll`, `metal in place`, `frame_wall`) and `concat.tsv` is exact; if it is not exact, the question becomes whether a composite fill is defined by the sum |
| Scroll policy | snap is the default (both studies); kept y phases are affordable where `scroll-kept` is within 10%° of `scroll` in time and 4 times° in `raster_bytes`; whether they are wanted is OQ-47's |
| Renderer-side pixel cache | worth a design where `scroll-blit` is under 0.75° of `scroll` on `simd`; on `metal`, `strips_wall` over `scroll` is reported as what a GPU-side move could approach, and decides nothing alone |
| Keep-alive load (OQ-45) | worth a design if, on a unit whose paced `heavy_wall` misses the 8.33 ms period its b2b frame meets, `warm` is under 0.8° of the paced row and `spin` is not |
| Layer-image hybrid, phase cache | at these counts the hybrid is needed for speed only where `whole` misses its budget paced; the phase cache only where `remade` misses it and `snap`'s frames are not accepted by eye |

## Testing plan

Unit tests only (section 8), written before each step by another agent to its
Must pass, each with a mutation run and restored (D-19); no existing test is
edited (D-16). The mutations: a leftover taken as own less inherited, the skip
left out (a1); a phase off by one (a2, a9); a kind that rasterizes everything
each frame, a raster kept, a blit moved the wrong way (a4, a5); a heavy slot
every cycle but one (a7).

## Portability notes

Everything is in `spinext-timing` and `spinext-testkit`; nothing enters the
core-portable subset, and no Vello type leaves the `baselines` feature. The
damage and depth counts are in tiles and keys, so they carry to Forma.

## Alternatives considered

- **A denser multi-app desktop instead of a page.** Its chrome and windows mix
  into the text's cost, and Vello needs glyph runs.
- **A crate of its own instead of a feature.** The same effect on the check,
  with a new workspace member and a second binary for `run` and `compare`.

## Open questions introduced

- **OQ-46 — A judged comparison between two blocks of one build.** Per-run
  ratios are reported here under no rule of when a difference is established.
- **OQ-47 — What measures how placed text looks.** Neither criterion of
  section 2, nor `snap_diff_px`, says what an eye accepts.

## Questions for the owner

**Q1. Vello's atlas rows.** (a) `features = ["text"]` on the optional
`vello_cpu` dependency, both atlas renderers (pick): no download by reading,
checked offline at a0. (b) `vello_hybrid` only, with a
direct optional `glifo` dependency for the glyph type: no `vello_cpu` glyph
rows. (c) No atlas rows: the bitmap-cache decision rests on study B's
inference.

**Q2. How many phases a glyph pool keeps as text grows.** Under either
answer a glyph is exactly antialiased where it is drawn; only its position is
rounded. Both outcomes are fixed by geometry, so the pick is the decision
itself: the count confirms the constants and adds the rasters and bytes saved.
(a) Relative (pick): the error may grow in pixels while its share of the glyph
is no worse than today's 4 phases at 14 px. That is 2 phases for 28 to 55 px
text and 1 from 56 px: letters sit up to 1/4 px and 1/2 px from their exact
pens, against 1/8 px today, and text moved slowly sideways steps by 1/2 px and
1 px; about a half and a quarter of the rasters at those sizes. The ground: a
displacement matters in proportion to the glyph's size, as spacing does. (b)
Absolute: no pixel more than 32 levels from exact, which is what 4 phases
give; keeps 4 phases at every size and saves nothing. (c) Both reported, the
choice left to the pool's design: builds the same and defers.

**Q3. The `warm` and `spin` rows.** (a) Included, the harness's probe kernel
as the load (pick): no new kernel, 17 s a unit; `warm` is the row the
keep-alive rule turns on. (b) Left out: OQ-45 stays as it is.

**Q4. A second game scene.** (a) Tiger only: the opaque skip stays untested.
(b) Also layers cut from Paris in five bands: tests depth (39 to 46 keys a
tile), 20 more blocks. (c) Also the hills unit of section 6 (pick): made in
code, 10 more blocks; it tests the opaque skip and full-width candidates,
study C's largest stated uncertainties. (b) and (c) can both be taken.

**Q5. `scroll-blit`.** (a) Included (pick): existing API, 4 blocks a unit; it
prices a pixel cache beside the rasters. The verdict is `simd`'s: on `metal`
the move is a CPU copy of the page that a GPU-side cache would not make, so
only the floor (`strips_wall`) is reported there. (b) Left out: that side of
study B's proposal 3 rests on its arithmetic.

**Q6. Runs.** (a) 8 a side, 16 a row (pick): about 3 hours of GPU. (b) 16 a
side: about 6 hours, narrower ranges.

**Q7. The four thresholds a design turns on** (every other ° only refutes a
prediction). 45 µs a step: a tile copy is worth a design where a heal costs
that much more than the copy (a tenth of a typing step). 1.25: a bitmap glyph
cache, where an atlas row is that much faster than Glyph `retained`. 0.75: a
renderer-side pixel cache, where `scroll-blit` is under that of `scroll` on
`simd`. 0.8: a keep-alive load, where `warm` is under that of the paced heavy
frame and `spin` is not. (a) As stated (pick). (b) The owner's figures, set
before a10.

**Q8. Gating.** (a) All steps approved now, run in order (pick). (b) a0 to a3
only, the timed groups after their report. The timed steps wait for 019's f0
under either, so (b) costs little time.

**Q9. The cost to the test cycle.** The new code is 5,000 to 6,000 lines with
its tests [I]. (a) Always compiled and held to about 10 s by a cap of 3,000
lines (the hills unit, `scroll-blit` on `metal` and `spin` dropped, set-up
shared); the cap is not believed to hold. (b) Always compiled, the
figure accepted: 11 to 13 s on every full check. (c) Behind the feature
`app-blocks` (pick): about 2 s on the default check, the rest only when
`FEATURES` asks; no new crate, no script change. It alone keeps the cycle
near what it is. Its cost: the default check stops compiling this code, so a change
elsewhere can break it unseen until its next run, as with `baselines`.

## What approval covers

This design with its picks; the names of sections 1 to 6, `strips_wall`
included; steps a0 to a10 on branches off `spinext`, the timed ones after
019's f0; the feature `app-blocks`; in the testkit, `textpage`,
`window_rects`, `prose` made `pub(crate)` and the glyph id in
`multiapp/text.rs`; `Params::rotation`, read by the new groups only and
outside the `params` item; the `text` feature on the optional `vello_cpu`
dependency; `text` and `text-baselines` run as one comparison; `ratios.tsv`
as a committed table under D-47; OQ-46 and OQ-47 entered in
`plan/open-questions.md`; the data directories of section 7; about 3 hours
alone on the GPU. No renderer crate, protected file, existing test, default
set, check script or corpus file changes.

## Not known

- Whether the offline build holds with `vello_cpu`'s `text` feature (a0);
  whether Vello's frames meet section 4's bound; what the atlas does with a
  fractional y; the atlas's real bytes (`cell_bytes` is a model of them).
- A heal's µs a tile on today's build (0.26 to 0.28 is an older one's); the
  new code's size, inferred from like files, and so Q9's (a) and (b).
- The game scene's real counts; how 019's f2 and f3 move the rows with chains;
  whether the probe kernel's load raises the GPU's clock as a real flush
  does; whether a paced result holds on a display (OQ-35).
- Leftover and depth on real sessions and nested views: none is recorded.
