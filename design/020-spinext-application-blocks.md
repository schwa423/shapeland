# 020 — Spinext: application-shaped measurements (damage counts, dense text, a first heavy frame, a game-shaped frame)
Status: Draft
Answers: study A proposals 1, 3 and 5, study B proposals 1 and 4 and the
measuring half of 3, study C proposal 1 (D-94); measures for OQ-45. Raises
OQ-46, OQ-47.

## Summary

**One count command and five opt-in block groups are added to
`spinext-timing`, in the order of what they cost to build and run: counts on
the CPU (damage and depth on the S2 recordings; glyph placement quality per
text size; whether placed glyph rasters sum to a line's raster), then dense
text at Glyph and Line granularity beside Vello's glyph runs and its glyph
atlas, then a paced "first heavy frame after light ones" block, then a
game-shaped frame of scrolled layers and re-rasterized characters. Nothing in
`spinext-core`, `-cpu`, `-simd`, `-metal` or `-retain` changes and no hook is
added. No crate is downloaded and no asset added. No group is in a default
set, in `spinext/scripts/check.sh` or in the corpus; the tests add at most
10 s to the full check tier.**

| Part | Measures | Decides | Study's figure, and what refutes it |
|---|---|---|---|
| Counts: damage | per step: own, inherited and leftover tiles; keys a tile after the opaque skip; a CPU copy a tile | the heal-or-copy rule; whether a subtree pixel cache is worth a design | leftover 0 in the median step; depth about 4, a cache pays past about 10 |
| Counts: text | pixel difference from exact placement at 1, 2, 4 phases and at Line, 16 sizes; glyph rasters summed against the line's | phases per size in a glyph pool; whether a concatenate-rasters operation is exact | 2 phases enough from 28 px, 1 from 56 px [I] |
| `text`, `text-baselines` | full, retained, typing and scroll frames at 2,000 to 32,000 glyphs, 14 and 28 px | bitmap glyph cache against raster cache, per size; Glyph against Line; the scroll policy | Glyph less Line grows 50 to 100 ns a glyph; under 5% apart means no concatenation |
| `first-heavy` | a heavy frame after 1, 10, 30 light frames at 120 and 60 Hz, against itself back to back, and after 10 ms of GPU load | whether a keep-alive load is worth a design (OQ-45) | GPU time 2 to 2.8 times the back-to-back value; load restores it |
| `game` | five scrolled layers, 500 shared instances, 8 characters of 91 rotating fills; 1080p and 4K; four layer policies | whether Spinext alone carries a side scroller, or the layer-image hybrid and a phase cache are worth designs | 1080p steady 3.4 to 4.5 ms; false above 6 ms back to back or 14 ms paced |

## Terms

- **em**: the font's design square. Text "at 14 px" has an em of 14 pixels;
  glyph sizes and pen positions scale with it.
- **Phase**: the fraction of a glyph's pen position, rounded to 1/P pixel. A
  raster sits on whole pixels, so a glyph needs a raster per phase it is drawn
  at. P = 4 today (`GLYPH_PHASES`).
- **Glyph, Line**: a fill per (glyph, phase), placed many times; or a fill per
  line of text (`spinext-testkit`'s `Granularity`).
- **Own, inherited, leftover**: the tiles a frame damages; the tiles the K − 1
  frames before it damaged, which an image of a K-image swapchain still lacks;
  inherited less own. **Depth**: keys (instance, tile pairs) left in a 16 × 16
  tile after the opaque skip (R41).
- **snap, phase, remade**: a layer scrolled by a fraction of a pixel is drawn
  at the nearest whole pixel; from rasters kept per quarter-pixel phase; or
  rasterized again.
- **b2b, paced**: frames back to back, judged; at a display's period, reported
  and not judged (D-44). [R] read, [M] measured and committed, [I] inferred.

## Context

D-94's studies (`research/app-damage-swapchain.md`, A;
`research/app-ui-framework-text.md`, B; `research/app-side-scroller.md`, C)
each end in a measurement. Their figures are inferred from frames that are not
the application's: the desktop scene has 2,223 glyph instances where a dense
editor has 20,000; no game-shaped scene has been drawn; the GPU's slow start
was seen on staged flushes, not frames (FS4, `flush-scenes-4` under
`research/spinext-gpu-scaling-probe/data`: Paris 7.3 ms b2b, 14.4 to 19.7
after 5 to 100 ms asleep).

## Goals / Non-goals

Goals: each study proposal above as a measurement with its prediction and
refuting figure; built from what the tree holds; opt-in.

Non-goals: any renderer change; a glyph pool, phase cache, keep-alive load or
compositor (each waits on these results); zoom, level crossings and deforming
outlines in the game frame (`bench-second` and design/018's blocks measure
them); shaping; a verdict between two blocks of one build (OQ-46); a judgment
of how text looks (OQ-47).

## Design

### 1. What is added

**Conclusion:** five groups, each selected only by `--blocks <group>` or by a
unit's name; a unit carries its surface size, so `--size` does not apply.
`Unit` gains five variants in `workloads/mod.rs`, each with a `*_UNITS`
constant chained into `unit_by_name` and a `--blocks` arm in `run.rs`.

| Group | Variant, constant | Units | File under `workloads/` |
|---|---|---|---|
| `tile-copy` | `Unit::TileCopy`, `TILE_COPY_UNITS` | `tile-copy` | `app_counts.rs` |
| `text` | `Unit::Text(&'static str)`, `TEXT_UNITS` | `text:2k-1280x800`, `text:8k-1920x1080`, `text:32k-3840x2160`, `text:8k@28-3840x2160` | `app_text.rs` |
| `text-baselines` | `Unit::TextBaselines(..)`, `TEXT_BASELINES_UNITS` | `text-baselines:` and the same four | `app_text_baselines.rs`, feature `baselines` |
| `first-heavy` | `Unit::FirstHeavy(..)`, `FIRST_HEAVY_UNITS` | `first-heavy:glyph-1280x800`, `first-heavy:tiger-2048x2048`, `first-heavy:paris-1280x800` | `first_heavy.rs` |
| `game` | `Unit::Game(..)`, `GAME_UNITS` | `game:1920x1080`, `game:3840x2160` | `game.rs` |

No default set, `PACED_UNITS` included, names a new unit, and each step's tests
assert it. `text-baselines` without the feature is refused as `baselines` is
(`BASELINES_NEEDS_FEATURE`). The count command is `spinext-timing app-counts
<damage|text> --out DIR [--s2 FILE]`, CPU only, as `flat-counts`. Rows are in
µs; a b2b block takes `b2b_samples` samples; every block writes its counts as
items.

### 2. The counts

**`app-counts damage`.** The nine 1280 × 800 S2 recordings (idle, typing,
scroll, scroll_eased, scroll_fractional, drag, fade, highlight, mixed: 30
frames, seed 1, three windows, density 1, Noto Sans from the corpus) at Glyph,
Line and Paragraph. They are defined in an example no crate can import
(`spinext-cpu/examples/measure.rs` 183-293), so the command restates them with
`MultiApp::record`. With O_f the 16 × 16 tiles frame f's damage touches and K
the swapchain's images (2 and 3): inherited I_f = O_(f−1) ∪ ... ∪ O_(f−K+1),
leftover I_f − O_f. Keys a tile come from the staged model over the whole
surface, as `spinext-metal/examples/stage_timing.rs` 531-590: `place_solid`,
`sort_packed`, then `segment_packed` (before the skip), `segment_solid` (after).

- `DIR/damage.tsv`, a row a frame: `recording`, `granularity`, `frame`,
  `startup` (1 for frames 0 to 2, left out of summaries: frame 0 damages the
  surface), `own_tiles`, `inh2`, `left2`, `inh3`, `left3`, `keys_own`,
  `keys_own_skip`, `keys_left2_skip`, `keys_left3_skip`.
- `DIR/depth.tsv`, frames 0, 15 and 29: `region` (`surface`, `window0` to
  `window2`), `tiles`, `keys`, `keys_skip`, `max_skip`, `hist_skip`
  (`keys:tiles,...`). Windows come from a new testkit accessor,
  `MultiApp::window_rects(&self) -> Vec<Rect>` (bottom to top).
- `DIR/damage-summary.tsv`, a row a recording and granularity: median and
  maximum of `own_tiles`, `left2`, `left3`; the share of steps with `left2` of
  0, at most 7, over 50 (study A's break-even is 7 to 50 tiles).
- With `--s2 FILE`: each frame's instance count, damaged pixels and
  `own_tiles` must equal the file's `instances`, `damaged_pixels` and
  `d_tiles` at tile 16, else exit 1.

**`tile-copy`.** Blocks `tile-copy/{T} tiles; cpu; b2b warm`, T = 8, 64, 512,
4000: T tiles of a seeded order copied between two 1280 × 800 `Target`s, 16
rows of 64 bytes each (the loop of `stages.rs` 705-715); row `copy_wall`. The
tree has no GPU copy over a tile list, and one would be a new GPU code path.

**`app-counts text`**, on `cpu`, with section 3's page at 4096 × 2048, as many
lines as fit, for each em of 10, 12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64,
96, 128, 192, 256 px (line height ⌈1.43 em⌉):

- `DIR/quality.tsv`: the frames at `Glyph { phases: 1 }`, `2`, `4` and at
  `Line`, each against the `Exact` frame: `em`, `variant`, `ink_px` (exact
  pixels below 255), `diff_px`, `over_8`, `over_32` (pixels differing by more
  than 8, 32 levels), `max_diff`, `sum_abs`, `rel` (`sum_abs` over the exact
  frame's Σ (255 − value)), `pen_max`, `pen_mean` (px), `pen_mean_em`.
  **Reading rule:** P phases suffice from the smallest em at and above which
  `rel` stays at or under `rel` of P = 4 at 14 px, today's setting.
- `DIR/concat.tsv`, the page of `text:2k-1280x800`: for each line, the
  `raster_value` of each glyph instance's raster at `Glyph { phases: 4 }`,
  `translated` to its place and summed (`RasterValue::add`), against the
  `raster_value` of the line's fill at `Line`: `lines`, `lines_equal`,
  `entries_differing`; and `line_entries`, `line_bytes`, `glyph_rasters`,
  `glyph_entries`, `glyph_bytes` (`RasterBytes::size`).

### 3. The text page and the `text` blocks

**Conclusion:** a page of body text, generated in `spinext-testkit` (a
test-support crate, not one of the five that must not change), drawn by five
frame kinds at two granularities. A new public module, built on `multiapp`'s
`GlyphSet`, `wrap` and `prose` (the last made `pub(crate)`):

```rust
// spinext-testkit/src/textpage.rs
pub struct PageConfig {
    pub size: SurfaceSize,
    pub em_px: f64,            // pixels per em
    pub line_height: i32,      // pixels from baseline to baseline
    pub margin: i32,           // left, right and top, pixels
    pub glyphs: Option<usize>, // L drawn lines: the fewest holding this many;
                               // None: as many as fit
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
    pub fn new(config: PageConfig) -> Result<TextPage, FontError>;
    pub fn lines(&self) -> usize; // L
    pub fn runs(&self, scroll: f64) -> Vec<RunLine>; // the L drawn lines
    /// Lines floor(scroll / line_height) .. + L, black on a white rectangle;
    /// scroll's fraction rounded to 1/y_phases px (1 or 4), a fill per y phase.
    pub fn scene(&mut self, p: Placement, scroll: f64, y_phases: u8) -> (SceneDesc, Vec<InstanceKey>);
    pub fn set_typed(&mut self, on: bool); // the last drawn line's last glyph
    pub fn pen_error(&self, p: Placement) -> (f64, f64); // max, mean |rounded - exact|, px
}
```

The units' pages: em 14 px, line height 20, margin 20 (`multiapp`'s body
style), `glyphs` 2,000, 8,000 and 32,000 (study B's densities); `8k@28` has em
28 and line height 40 (14 pt text at display scale 2); `extra_lines` 64, seed
1, Noto Sans from the corpus (an error without it, as `typing`). Blocks:
`text/{unit}/{glyph|line} {kind}; {metal in place|simd}; b2b warm`; f is the
frame's number, tri(f) the triangle wave 0, 1, ..., 64, 63, ..., 0, ...:

| Kind | Frame f | Rasters |
|---|---|---|
| `full` | scroll 0 | every fill prepared (`spinext_core::prepare`), rasterized, released after the frame |
| `retained` | scroll 0 | made at set-up |
| `typing` | `set_typed(f odd)`; damage `keyed_damage` of the two frames | a fill the last frame lacked is prepared and rasterized; a raster the frame does not use is released |
| `scroll` | scroll `line_height` · tri(f): one line enters a frame | as `typing` |
| `scroll-kept` | scroll (`line_height` + 0.25) · tri(f), `y_phases` 4 | as `typing`, but a raster is released only when its line, or its (glyph, x phase), leaves the page: up to four y phases are held |

`scroll` is also the snapped policy's frame, and `full` a fractional scroll
with nothing kept. `metal` runs all five; `simd` runs `retained` and `scroll`:
14 blocks a unit. Rows: `frame_wall`, `frame_cpu`, `prepare_wall`, and on
`metal` `gpu_cb_plain` (`plain_measures`). Items: `instances`, `fills`,
`rasters_held`, `raster_bytes` (Σ `Intermediates::bytes`), `rasters_made` (a
frame), `candidates` (`key_log()`), `keys_skipped`. Before timing, a kind's
first four frames equal `cpu`'s byte for byte (`check_equal`).

### 4. Vello's glyph runs and atlas

**Conclusion:** five renderers draw the same page from `TextPage::runs`,
behind the feature `baselines`, the one place Vello types are allowed (D-18).
Blocks `text-baselines/{unit}/{renderer}-{full|scroll}`, rows `frame_wall` and
`frame_cpu` as `baselines`; `full` builds the scene anew at scroll 0; `scroll`
is `text`'s `scroll`.

| Renderer | Call (Vello at 9f56470) |
|---|---|
| `vello` | `Scene::draw_glyphs` (`vello/src/scene.rs:455`), `.font_size`, `.hint(false)`, `.draw`; `scroll` appends the encoded page under a translation |
| `vello_hybrid`, `vello_hybrid-atlas` | `Scene::glyph_run` (`sparse_strips/vello_hybrid/src/scene.rs:753`), `.atlas_cache(false\|true)` (`glifo/src/glyph.rs:945`), `.fill_glyphs` |
| `vello_cpu-t8`, `vello_cpu-t8-atlas` | `RenderContext::glyph_run` (`sparse_strips/vello_cpu/src/render.rs:445`), the same builder; `full` only |

- **Enabling the atlas takes no download [R].** Both glyph runs set
  `atlas_cache_enabled: false` (lines 765 and 457 of the two files above); the
  builder's `atlas_cache(true)` turns it on, and `vello_hybrid`'s render fills
  and ages the atlas in its `Resources`
  (`sparse_strips/vello_hybrid/src/render/wgpu/mod.rs:440`). `vello_hybrid`'s
  `text` feature is already on (its default). `vello_cpu` needs `features =
  ["text"]` on `spinext-timing`'s optional dependency
  (`sparse_strips/vello_cpu/Cargo.toml:48`), which also gives the glyph type
  (`vello_cpu::Glyph`, `sparse_strips/vello_cpu/src/lib.rs:176`). `glifo`
  0.3.0 is in `Cargo.lock` under both crates, and it and its dependencies are
  in the local registry. This is by reading: step a4 starts with `cargo build
  --offline --features baselines` and stops for the owner if that fails or
  the lock would change.
- The atlas is "highly experimental" by its own comment
  (`glifo/src/glyph.rs:943`); it keys 4 horizontal subpixel buckets
  (`glifo/src/atlas/key.rs:24`) and caches up to 128 px per em
  (`glifo/src/atlas/cache.rs:69`). Its rows are labelled so.
- Hinting is off everywhere, as Spinext draws unhinted outlines. Each
  renderer's first frame is compared with `cpu`'s `Line` frame by
  `pixel_diff`: the share over `DIFF_CHANNEL` is an item, and over
  `DIFF_BOUND` the block stops.

### 5. `first-heavy`

**Conclusion:** one paced block is a cycle of N light frames and one heavy
frame; the heavy frame's rows stand beside the same frame run back to back.

| Unit | Heavy frame | Light frame |
|---|---|---|
| `glyph-1280x800` | step 15 of S2's typing recording at Glyph, rendered in place over the whole surface; no new raster (study A's test) | the same frame over the step's damage |
| `tiger-2048x2048`, `paris-1280x800` | `bench-second`'s zoom frame: its two views in turn, every raster new (second preparation) | the last heavy frame's `Frame` rendered in place over the 64 × 64 px at the surface's centre |

Blocks: `first-heavy/{unit}/b2b` (`Pace::B2b`, heavy frames only);
`first-heavy/{unit}/after {N} light; paced {8.33|16.7} ms` for N = 1, 10, 30
(`Pace::Paced { period_ns: 8_333_333 | 16_666_667, warmup: N + 1 }`,
31 · (N + 1) frames); and `...after 30 light; paced 8.33 ms; warm`, where the
heavy slot first runs `GpuProbe::run(WorkFactor::Four)` on its own queue for
10 ms (row `warm_wall`). Rows by slot (the host groups rows by name):
`light_wall`, `light_gpu`; `heavy_wall`, `heavy_cpu`, `heavy_prepare`, and
`heavy_gpu`, the frame's GPU time (`gpu_frame` where design/019's rows exist,
else `gpu_cb_plain`). The report gives each paced `heavy_*` over the b2b row;
the host's `period_ns` item makes `compare` mark the paced rows `paced`. A
probe slot (one in 30) takes a slot, not a frame of the cycle. Pixel checks
before timing are `typing`'s and `bench-second`'s.

### 6. `game`

**Conclusion:** the frame is driven on `FlatRenderer` directly, as
`frame-gpuflat-metal` is (`workloads/flat_metal/gpuflat.rs`): paths uploaded
once (`upload_flat`), placed each frame (`place_figures`, `validate_placed`),
`rasterize_placed_all`, `render_in_place` over the whole surface, `wait()`.
The block holds the layers' raster ids itself: the retention layer retires
what a frame did not request, which is the policy under test.

The scene is the Tiger's 182 fills in paint order (`load_unit`'s scene; its
fills average about 1,000 pieces, as study C assumes; Paris's are small).
W × H is the surface, s = H / 1080; a path is flattened at the smallest power
of two at or above its scale (design/017's level). Back to front:

| Part | Content | Moves |
|---|---|---|
| sky | one opaque rectangle | never |
| layers 1 to 5 | whole Tigers of height 0.70, 0.75, 0.80, 0.85, 0.90 · H standing on the surface's bottom edge, at a pitch of ⌊2.25 H⌋ px, layer k starting at ⌊0.45 k H⌋; one raster set a layer, shared by its copies | x less 0.1, 0.2, 0.3, 0.5, 0.7 of the camera |
| playfield | 500 instances of 20 rasters (fills 0, 9, ..., 171 at Tiger height 0.25 H): instance i is raster i mod 20 at x = (i mod 50)⌊W/50⌋, y = ⌊i/50⌋⌊H/10⌋ | x less the camera, modulo W |
| characters | 8, each the 91 even-numbered fills at Tiger height 200 s, centred at ((c + 0.5) W/8, 0.75 H) | rotated about its centre by 0.2 sin(2π(f + 2c)/16) rad: 728 fills placed and rasterized every frame, released after it |

The camera is at step · tri(f) px. Policies, each a block
`game/{W}x{H}/{policy}; metal in place; {b2b warm|paced 16.7 ms|paced 8.33
ms}` (paced: `paced_frames` frames after `paced_warmup`; `snap`: b2b only; 10
blocks a unit):

| Policy | Step | Layers and playfield |
|---|---|---|
| `whole` | 10 px: every offset whole | instances move; nothing rasterized |
| `snap` | 2.5 px | offsets rounded to whole pixels; item `snap_diff_px`, pixels differing from `remade`'s frame |
| `phase` | 2.5 px: offsets are exact quarters | a raster set per phase used (up to 4), made at set-up; instances pick the frame's set |
| `remade` | 2.5 px | every layer placed at its offset and rasterized each frame, the last frame's released |

Rows: `frame_wall`, `frame_cpu`, `prepare_wall` (placing), `gpu_cb_plain`.
Items: `fills_in_view`, `instances`, `pieces_bound` (Σ `PlacedBounds` pieces
of a frame's new rasters), `candidates`, `keys_skipped`, `chains`
(`flush_log()`), `rasters_held`, `raster_bytes`, `phases_held`. Before timing:
`whole`'s and `remade`'s first two frames equal `simd`'s of the same fills
(`place`, `transform_flat`), and `phase`'s equal `remade`'s, byte for byte.
Estimated [I], at 1080p: 910 layer fills and about 0.98 M pieces remade a
frame, about 150 k candidates, 164 k to 180 k character pieces.

### 7. Running, judging, committing

Each group is run by `compare BIN BIN --runs 8 --blocks <group>`, the binary
against itself as `vello-scenes` was: every figure exists twice, and a row's
A/A interval is its noise. `compare` judges one row in two builds, so a ratio
between two blocks (Glyph over Line, Spinext over Vello) is given with both
rows' quartiles and called a difference only outside both A/A intervals; paced
rows are reported, not judged (D-44). Committed: `runs.tsv`, `summary.tsv` and
`compare.tsv` under `spinext/reports/data/app-<group>/`, the count tables under
`spinext/reports/data/app-counts/`; never samples (D-46, D-47), no process
name (D-41). All five groups take about 8 minutes a run [I]: 2 hours at 8 runs
a side, alone on the GPU.

### 8. The test cycle

**Conclusion:** at most 10 s of test time added to `check.sh full` over all
steps, no new test executable, nothing in either tier's commands, no file
under `spinext/corpus`, no corpus exception.

- A b2b block's warm-up alone is 0.5 to 2 s, so tests call the blocks' frame
  and count functions directly on small surfaces; only a5 runs a host block
  (period 1 ms, N = 1, two cycles). Names and group selection are pure.
- Every test is a unit test in its module: a new test executable costs about
  2 s to build (`spinext/reports/test-cycle.md`). New library code is held
  under 3,000 lines, about 3 s on the library's test build [I, from 32,000
  lines in 22 to 35 s].
- Allotments, s: a1 1, a2 2, a3 2.5, a4 0 (its tests need `FEATURES=baselines`,
  which the default check does not set), a5 1.5, a6 3. Each step's report gives
  the GPU step's time and test count before and after; over its allotment, a
  step trims tests before it merges.

## Steps

Each built step follows a test step by a different agent (D-19), on a branch
off `spinext`, merged after approval (D-83 item 3). The cheapest result that
can change a decision comes first.

| Step | Builds | Must pass |
|---|---|---|
| a1 | `app-counts damage`, `window_rects`, `tile-copy` | the `--s2` check on all 27 recordings; hand-made frames give the tile sets worked by hand; existing tests unedited |
| a2 | `textpage`; `app-counts text` | `Glyph { 4 }` and `Line` pens equal `multiapp`'s `layout`; `Exact` against itself differs nowhere; pen error at most 1/(2P) px |
| a3 | group `text` | each kind's frames equal `cpu`'s; `scroll-kept` holds at most four y phases a line or glyph |
| a4 | group `text-baselines`, `vello_cpu`'s `text` feature | the offline build with `Cargo.lock` unchanged; each renderer within `DIFF_BOUND` of `cpu` |
| a5 | group `first-heavy` | a cycle of N + 1 has one heavy slot; `heavy_*` rows only on it; paced rows marked `paced` |
| a6 | group `game` | section 6's equalities; `whole` and `phase` rasterize 728 fills a frame; offsets as the table |
| a7 | report `spinext/reports/app-blocks.md`: every prediction against its row; the decisions below as recommendations; `plan/` updated | |

## Predictions

| Part | Figure | False if |
|---|---|---|
| damage | median `left2` and `left3` are 0 on every recording [I, study A section 2] | a median over 7 tiles, or over 10% of steps above 50 |
| damage | depth: mean `keys_skip` at most 5 on the surface and each window [I, study A: about 4] | a window's mean over 10 |
| `tile-copy` | 17 to 28 ns a tile at 4,000 tiles [I, the copy back's 0.07 to 0.11 ms] | over 60 ns |
| quality | `rel` falls as 1/(P · em): 2 phases suffice from 28 px, 1 from 56 px [I] | `rel` of P = 2 at 28 px, or of P = 1 at 56 px, over 1.5 times P = 4's at 14 px |
| concat | every line's sum equals the line's raster (study B's identity) | `lines_equal` under 95% of `lines` |
| `text` | Glyph `retained` on `metal`: `frame_cpu` rises 20 to 35 ns a glyph from 2k to 32k [M at 2,223] | over 60 ns |
| `text` | Glyph less Line, `retained` and `scroll`: 50 to 100 ns a glyph, so over 5% from 8k up [I] | within 5% at 32k |
| `text` | `typing` within 10% between Glyph and Line, flat in density [M at 2,223: 494 to 516 and 451 to 533 µs] | either doubles from 2k to 32k |
| `text` | `full`: Line over Glyph at least 3 at 32k [I: distinct glyph fills are bounded, lines are not] | under 1.5 |
| baselines | Glyph `scroll` under a third of `vello` and `vello_hybrid` `full` at 8k [I, study B: 3.5 to 11 times] | over a half |
| baselines | a glyph raster 0.55 to 0.66 KB at 14 px against an atlas cell's 0.15 KB [I, study B] | under 0.3 KB |
| `first-heavy` | paced over b2b at N = 30: `heavy_wall` 2.5 to 3.5 on `glyph` [M: 2.86 to 3.40 against 0.98 to 1.12 ms]; `heavy_gpu` 1.4 to 2.8 on Tiger and Paris [I, FS4] | under 1.2: no slow start reaches a frame |
| `first-heavy` | N = 1 within 1.3 times N = 30; `warm` within 1.1 times b2b [M, FS4: 7.5 against 7.3 ms] | `warm` recovers under half the difference |
| `game` | 1080p `whole`: b2b 3.4 to 4.5 ms; paced 16.7 ms, 7 to 12 | over 6; over 14 (study C proposal 1) |
| `game` | 1080p `remade`: b2b 5.7 to 7.8; `phase` within 5% of `whole` | `remade` paced over 16.7 |
| `game` | 4K `whole`: b2b 8.7 to 10.5; `remade` 13.4 to 16.2 | `whole` under 8.3 (4K at 120 Hz then fits) or over 16.7 |

The game's figures are study C's for its assumed counts; the report recomputes
its section 2 model on the block's items (passes 0.25 ms and 10 to 14 ns a
candidate; a chain 0.35 to 0.45 ms and 2.5 to 3.0 ns a piece; 0.4 to 0.6 µs a
placed fill; 0.25 to 0.3 ms of wall beyond), and the model is false outside
0.75 to 1.33 times its range. A result that straddles a threshold is run once
more and read alone, as design/019.

**What each result decides** (a7 recommends; the owner decides):

| Decision | Rule |
|---|---|
| Heal or copy | leftover at most 7 tiles in 90% of steps: heal always; a copy is designed only for the frame after a pause |
| Subtree pixel cache | worth a design only if a window's depth passes 10 |
| Glyph pool phases | the phase count per size, from the reading rule |
| Bitmap glyph cache | worth a design for a size (14 or 28 px) if an atlas renderer draws `full` or `scroll` at least 1.25 times faster than Spinext's Glyph rows there; else the raster cache stands |
| Concatenation | worth a design only if Line beats Glyph by over 5% at 8k or more and `concat.tsv` shows the sum exact |
| Scroll policy | kept y phases if `scroll-kept` is within 10% of `scroll` at Glyph; else snap |
| Keep-alive load (OQ-45) | worth a design if a unit's `heavy_wall` is 1.3 times b2b or more and `warm` recovers at least half of it |
| Layer-image hybrid, phase cache | the hybrid is needed for speed only where `whole` misses its budget paced; the phase cache only where `remade` misses it and `snap`'s frames are not accepted by eye |

## Testing plan

Unit tests only (section 8), written before each step by another agent, each
with a mutation run and restored (D-19); no existing test is edited (D-16).

- a1: tile sets, union and subtraction on hand-made rectangles (a leftover
  taken as own less inherited is caught); the keys of two instances under an
  opaque cover (the skip left out is caught).
- a2: the page on `TextSource::Synthetic` at 256 × 64: pens, phases, lines,
  `set_typed`; the counts on hand-made frames and rasters.
- a3, a6: on `metal` at 256 × 64 and 320 × 180, a few frames a kind or policy
  against `cpu` or `simd` (a raster not released, a phase set off by one, are
  caught). a4 (feature `baselines`): one 256 × 64 frame a renderer. a5: the
  slot rule as a pure function; one tiny host run.

## Portability notes

Everything is in `spinext-timing` and `spinext-testkit`; nothing enters the
core-portable subset, and no Vello type leaves the `baselines` feature. The
damage and depth counts are in tiles and keys, so they carry to any renderer
of this shape, Forma included.

## Alternatives considered

- **The blocks in a default set or the corpus.** Refused by the owner's
  constraint: a run is minutes, and the corpus is the test cycle.
- **A denser multi-app desktop instead of a page.** Its chrome and windows mix
  into the text's cost, and Vello needs glyph runs.
- **The game through the demo's `Stage` or the retention layer.** A stage
  draws one scene under one view; the layer's retirement is the policy tested.
- **A bitmap atlas built in Spinext**, or **a crate of its own for these
  blocks**: the first is a build, not a measurement; the second is taken up if
  section 8's 3 s of build is passed.

## Open questions introduced

- **OQ-46 — A judged comparison between two blocks of one build.** `compare`
  judges a row across builds; Glyph against Line, or Spinext against a
  baseline, is read from A/A intervals by hand here.
- **OQ-47 — What measures how placed text looks.** `rel` counts levels; it
  does not say what an eye accepts in spacing.

## Questions for the owner

**Q1. Vello's atlas rows.** (a) `features = ["text"]` on the optional
`vello_cpu` dependency, both atlas renderers (pick): no download by reading,
confirmed offline at a4. (b) `vello_hybrid` only, with a direct optional
`glifo` dependency for the glyph type: no `vello_cpu` glyph rows. (c) No atlas
rows: the bitmap-cache decision rests on study B's inference.

**Q2. The `warm` variant of `first-heavy`.** (a) Included, the harness's probe
kernel as the load (pick): no new kernel, 8 s a run, half of OQ-45's answer.
(b) Left out until a load is designed.

**Q3. Runs.** (a) 8 a side (pick): about 2 hours of GPU for all groups. (b)
16: about 4 hours, narrower intervals on b2b rows.

**Q4. A Paris-backed game unit.** (a) Tiger only (pick). (b) Also layers cut
from Paris in five bands (39 to 46 keys a tile): 20 more blocks; it bounds
study C's largest uncertainty for 4K, the candidates a tile.

**Q5. The reading rules.** (a) As stated (pick): the thresholds are this
design's where a study gave none (1.25, 1.3, 10%, 90%). (b) The owner's own
figures, set before a7.

**Q6. Gating.** (a) All steps approved now, run in order (pick). (b) a1 and a2
only; the timed groups after their report.

## What approval covers

This design with its picks; the names of sections 1 to 6; steps a1 to a7 on
branches off `spinext`; `textpage` and `window_rects` in the testkit; the
`text` feature on the optional `vello_cpu` dependency. No renderer crate,
protected file, existing test, default set, check tier or corpus file changes.

## Not known

- Whether the offline build holds with `vello_cpu`'s `text` feature; whether a
  test can observe that the atlas is in use; what the atlas does with hinting
  off and a fractional y.
- The game scene's real counts, and so which study figure applies.
- Whether the probe kernel's load raises the GPU's clock as a real flush does;
  whether a paced result holds on a display (OQ-35).
- How the S2 recordings' leftover compares with real sessions': none exists.
