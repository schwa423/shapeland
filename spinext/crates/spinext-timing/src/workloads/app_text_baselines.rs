// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `text-baselines` blocks (design/020 section 4), macOS and the
//! features `app-blocks` and `baselines` only: the pages of the `text`
//! blocks ([`super::app_text`]) drawn by Vello's renderers from
//! [`TextPage::runs`], back to back, offscreen. A unit
//! ([`super::TEXT_BASELINES_UNITS`]) has the page and the surface of the
//! `text` unit of its name ([`super::app_text::unit_page`]).
//!
//! Blocks are named `text-baselines/{unit}/{renderer}-{frame}`
//! ([`text_baseline_blocks`]), six a unit:
//!
//! | Renderer | Call | Frames |
//! |---|---|---|
//! | `vello` | `vello::Scene::draw_glyphs` | `full` |
//! | `vello_hybrid` | `vello_hybrid::Scene::glyph_run`, `.atlas_cache(false)` | `full` |
//! | `vello_hybrid-atlas` | the same, `.atlas_cache(true)` | `full`, `scroll-frac` |
//! | `vello_cpu-t8` | `vello_cpu::RenderContext::glyph_run`, `.atlas_cache(false)`, eight worker threads | `full` |
//! | `vello_cpu-t8-atlas` | the same, `.atlas_cache(true)` | `full` |
//!
//! `full` draws the page at scroll 0, `scroll-frac` at `scroll-kept`'s
//! positions, (line_height + 0.25) · tri(f) ([`frame_scroll`]). Every frame
//! builds the renderer's scene anew: the white rectangle over the surface,
//! then a glyph run a line in black, unhinted, at the page's em. An atlas
//! stays warm; Vello evicts an entry unused for more than 64 frames.
//!
//! **Vello's atlas is "highly experimental" by its own comment** (`glifo`'s
//! `GlyphRunBuilder::atlas_cache`), and its blocks' `note` items say so. It
//! holds a glyph at four x phases, and draws it at the whole pixel at or
//! above its baseline: a fraction of y is dropped, so `scroll-frac` shows a
//! page up to 3/4 px off, where `scroll-kept` draws the exact quarter. The
//! two draw unlike pictures: their pair is reported with `scroll-frac`'s
//! `rel` item beside it, and no rule reads it.
//!
//! **The timed span** holds no layout: [`BaselineFrames`] is made from a
//! page already laid out. Rows, microseconds: `frame_wall`; `frame_cpu` (the
//! measuring thread's, which on `vello_cpu-t8` polls for its workers' strips
//! without sleeping: that block is read on `frame_wall`);
//! `build_wall`; `encode_wall`. Which work falls in which row, beside the
//! `text` blocks':
//!
//! | Work | `text`, Glyph | `text-baselines` |
//! |---|---|---|
//! | the drawn lines found, the glyphs' records written into new vectors | `build_wall` | `build_wall` ([`page_glyphs`]) |
//! | a glyph's x rounded to a phase, its held raster or atlas cell looked up | `build_wall` (the phase and fill in `scene`, the raster in `to_frame`) | atlas: `encode_wall`; without an atlas no phase, the outline's lookup in `encode_wall`, on `vello` in the render |
//! | the white rectangle | `build_wall` (an instance) | `encode_wall` |
//! | an outline flattened and cut into strips | `prepare_wall` and the rasterize call, new fills only | `vello_hybrid`, `vello_cpu-t8`: `encode_wall`, every glyph every frame; with the atlas only a glyph it lacks, in the render; `vello`: the render, on the GPU. On `vello_cpu` the eight threads make the strips, while this one copies each outline out to them and the strips back, and polls until they are done |
//! | the frame's tables, submission, the GPU's work or the threads', the wait | `frame_wall` alone | `frame_wall` alone |
//! | what the frame leaves dropped | untimed, in `setup` | untimed, in `setup`; the renderer's scene cleared for the next frame in `encode_wall` |
//!
//! So the two `build_wall`s are not alike: `text`'s holds the glyph records,
//! the phase and lookup, and the white rectangle; Vello's the glyph records
//! only, its `encode_wall` the rest, atlas lookups and strips included.
//! `frame_wall` less `build_wall`, on which D-108 reads the rule for a
//! bitmap glyph cache, is therefore the most an atlas block's frame costs
//! beside Spinext's, and `frame_wall` less both rows the least. The rule is
//! read both ways, each over Glyph `retained`'s `frame_wall` less
//! `build_wall` ([`cache_rule_pairs`]), and gives an answer only where the
//! two agree.
//!
//! The vectors are made before any call, where an iterator over the page's
//! runs would do: that costs the frame a write and a read of 12 bytes a
//! glyph, and is what gives `build_wall` its like here.
//!
//! READING: `vello_cpu`'s `flush`, which waits for the worker threads that
//! make the strips, ends `encode_wall` ("strips included").
//!
//! **Before timing** ([`baseline_checked`]), frame 0, the page at scroll 0
//! for either frame kind, is compared with `cpu`'s frame at
//! [`Placement::Exact`], whose pens are the runs': its `rel` ([`rel`]) must
//! be at most twice that of `Glyph { phases: 4 }` on the page
//! ([`PageCheck`]). Items: `rel`, for `full` frame 0's, for `scroll-frac`
//! those of the frames 1 to 4 against `cpu`'s at the same scroll, six
//! digits after the point, joined by a comma, which stop nothing;
//! `rel_bound`; `glyphs` and `lines`, of frame 0; `threads`; for an atlas
//! `atlas_glyphs`; `note`. The timed frames go on from the check's.

use std::fmt::{self, Write as _};
use std::time::Instant;

use spinext_core::{Color, SurfaceSize, TileSize};
use spinext_metal::metal::MTLCreateSystemDefaultDevice;
use spinext_testkit::multiapp::{TextSource, noto_sans};
use spinext_testkit::textpage::{PageConfig, Placement, TextPage};
use vello_cpu::color::palette::css::{BLACK, WHITE};
use vello_cpu::kurbo::Affine;
use vello_cpu::peniko::{Blob, Fill, FontData};

use super::app_counts::RatioPair;
use super::app_text::{TextBlock, TextKind, TextRenderer, tri, unit_page};
use super::baselines::{
    Baseline, ComputeBaseline, CpuBaseline, HybridBaseline, rows, surface_rect,
};
use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::cpu_bytes;
use super::{TEXT_UNITS, Unit, ordered_blocks};

/// What draws a `text-baselines` block, in the listed order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VelloRenderer {
    /// `vello`, the compute renderer.
    Compute,
    /// `vello_hybrid`, no atlas.
    Hybrid,
    /// `vello_hybrid-atlas`.
    HybridAtlas,
    /// `vello_cpu-t8`: eight worker threads, no atlas.
    Cpu8,
    /// `vello_cpu-t8-atlas`.
    Cpu8Atlas,
}

/// What a frame of a `text-baselines` block draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VelloFrame {
    /// The page at scroll 0.
    Full,
    /// The page at `scroll-kept`'s positions.
    ScrollFrac,
}

/// One block of a `text-baselines` unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextBaselineBlock {
    /// What draws it.
    pub renderer: VelloRenderer,
    /// The frames.
    pub frame: VelloFrame,
}

impl VelloRenderer {
    /// The threads that draw: `vello_cpu`'s workers, or the measuring one.
    fn threads(self) -> u16 {
        match self {
            VelloRenderer::Cpu8 | VelloRenderer::Cpu8Atlas => 8,
            VelloRenderer::Compute | VelloRenderer::Hybrid | VelloRenderer::HybridAtlas => 1,
        }
    }

    /// Whether it keeps Vello's glyph atlas.
    pub fn atlas(self) -> bool {
        matches!(self, VelloRenderer::HybridAtlas | VelloRenderer::Cpu8Atlas)
    }

    /// The renderer's name in a block's.
    pub fn name(self) -> &'static str {
        match self {
            VelloRenderer::Compute => "vello",
            VelloRenderer::Hybrid => "vello_hybrid",
            VelloRenderer::HybridAtlas => "vello_hybrid-atlas",
            VelloRenderer::Cpu8 => "vello_cpu-t8",
            VelloRenderer::Cpu8Atlas => "vello_cpu-t8-atlas",
        }
    }
}

impl TextBaselineBlock {
    /// The block's name in the unit `unit` (`2k-1280x800`, ...):
    /// `text-baselines/{unit}/{renderer}-{frame}`.
    pub fn name(&self, unit: &str) -> String {
        let frame = match self.frame {
            VelloFrame::Full => "full",
            VelloFrame::ScrollFrac => "scroll-frac",
        };
        format!("text-baselines/{unit}/{}-{frame}", self.renderer.name())
    }
}

/// The blocks of a `text-baselines` unit in the listed order (a run with an
/// odd rotation reverses it, as a `text` unit's).
///
/// READING: section 4's order, by renderer as its first table lists them,
/// `full` before `scroll-frac`; its second table lists the same.
pub fn text_baseline_blocks() -> Vec<TextBaselineBlock> {
    use VelloFrame::{Full, ScrollFrac};
    use VelloRenderer::{Compute, Cpu8, Cpu8Atlas, Hybrid, HybridAtlas};
    [
        (Compute, Full),
        (Hybrid, Full),
        (HybridAtlas, Full),
        (HybridAtlas, ScrollFrac),
        (Cpu8, Full),
        (Cpu8Atlas, Full),
    ]
    .map(|(renderer, frame)| TextBaselineBlock { renderer, frame })
    .to_vec()
}

/// Section 7's pairs of the `text-baselines` blocks, for each unit: each
/// Vello block over every `text` block section 4 stands beside it, then
/// each atlas block over its own renderer's `full` without the atlas, on
/// `frame_wall`.
///
/// READING: Vello's row is the numerator, the table's first column over its
/// second; "its own renderer's `full`" is the block without an atlas ("what
/// a bitmap cache buys"), for `scroll-frac` too; the one reading across
/// pairs (Glyph `scroll` over `vello-full` and `vello_hybrid-full`) "enters
/// no rule" and is in section 7's list of pairs in no words, so it is none.
pub fn baseline_pairs() -> Vec<RatioPair> {
    use TextKind::{Full, Retained, Scroll, ScrollKept};
    use VelloFrame::ScrollFrac;
    use VelloRenderer::{Compute, Cpu8, Cpu8Atlas, Hybrid, HybridAtlas};
    const LINE: Placement = Placement::Line;
    let mut out = Vec::new();
    for unit in units() {
        let mut pair = |num: TextBaselineBlock, den: String| {
            out.push(RatioPair {
                num: num.name(unit),
                den,
                rows: vec!["frame_wall".to_string()],
            });
        };
        for block in text_baseline_blocks() {
            let beside: &[(Placement, TextKind)] = match (block.renderer, block.frame) {
                (Compute | Hybrid | Cpu8, _) => &[(GLYPH, Full), (LINE, Full)],
                (HybridAtlas, VelloFrame::Full) => &[(GLYPH, Retained), (GLYPH, Scroll)],
                (HybridAtlas, ScrollFrac) => &[(GLYPH, ScrollKept)],
                (Cpu8Atlas, _) => &[(GLYPH, Retained)],
            };
            let renderer = beside_renderer(block.renderer);
            for &(placement, kind) in beside {
                let text = TextBlock {
                    placement,
                    kind,
                    renderer,
                };
                pair(block, text.name(unit));
            }
        }
        for block in text_baseline_blocks() {
            let own = match block.renderer {
                HybridAtlas => Hybrid,
                Cpu8Atlas => Cpu8,
                Compute | Hybrid | Cpu8 => continue,
            };
            let own = TextBaselineBlock {
                renderer: own,
                frame: VelloFrame::Full,
            };
            pair(block, own.name(unit));
        }
    }
    out
}

/// The pairs on which the rule for a bitmap glyph cache is read (design/020
/// "What each result decides", D-108): for each unit, an atlas's `full` over
/// Glyph `retained` beside it, on `metal` and on `simd`, in the module's two
/// readings: `frame_wall` less `build_wall`, and Vello's less `encode_wall`
/// too.
pub fn cache_rule_pairs() -> Vec<RatioPair> {
    let mut out = Vec::new();
    for unit in units() {
        for renderer in [VelloRenderer::HybridAtlas, VelloRenderer::Cpu8Atlas] {
            let num = TextBaselineBlock {
                renderer,
                frame: VelloFrame::Full,
            };
            let den = TextBlock {
                placement: GLYPH,
                kind: TextKind::Retained,
                renderer: beside_renderer(renderer),
            };
            out.push(RatioPair {
                num: num.name(unit),
                den: den.name(unit),
                rows: vec![
                    "frame_wall-build_wall".to_string(),
                    "frame_wall-build_wall-encode_wall/frame_wall-build_wall".to_string(),
                ],
            });
        }
    }
    out
}

/// The `text` blocks' Glyph placement.
const GLYPH: Placement = Placement::Glyph { phases: 4 };

/// The `text` renderer whose blocks stand beside `renderer`'s.
fn beside_renderer(renderer: VelloRenderer) -> TextRenderer {
    match renderer {
        VelloRenderer::Cpu8 | VelloRenderer::Cpu8Atlas => TextRenderer::Simd,
        VelloRenderer::Compute | VelloRenderer::Hybrid | VelloRenderer::HybridAtlas => {
            TextRenderer::MetalInPlace
        }
    }
}

/// The names of the `text` units, which are the `text-baselines` units'.
fn units() -> impl Iterator<Item = &'static str> {
    TEXT_UNITS.into_iter().filter_map(|u| match u {
        Unit::Text(unit) => Some(unit),
        _ => None,
    })
}

/// The scroll of frame `f` of `frame` on `page`: 0 for `full`,
/// (line_height + 0.25) · tri(f) for `scroll-frac`, tri over the page's
/// `extra_lines`, as `scroll-kept`.
pub fn frame_scroll(page: &TextPage, frame: VelloFrame, f: u64) -> f64 {
    match frame {
        VelloFrame::Full => 0.0,
        VelloFrame::ScrollFrac => {
            let lines = tri(f, page.extra_lines() as u64) as f64;
            (f64::from(page.line_height()) + 0.25) * lines
        }
    }
}

/// The drawn lines of `page` at `scroll` as a renderer's glyphs, a vector a
/// line, top to bottom: `glyph` of each glyph's id, its exact pen x and its
/// baseline less the scroll, in surface pixels, in the line's order. This
/// is what `build_wall` times.
///
/// READING: a glyph run a line, as a client that lays out lines has it.
pub fn page_glyphs<G>(
    page: &TextPage,
    scroll: f64,
    glyph: impl Fn(u32, f32, f32) -> G,
) -> Vec<Vec<G>> {
    let (lines, up) = page.runs(scroll);
    lines
        .iter()
        .map(|line| {
            let y = (line.baseline - up) as f32;
            line.glyphs
                .iter()
                .map(|g| glyph(u32::from(g.id), g.x as f32, y))
                .collect()
        })
        .collect()
}

/// A block's renderer with its surface.
enum Engine {
    Compute(Box<ComputeBaseline>),
    Hybrid(Box<HybridBaseline>),
    Cpu(Box<CpuBaseline>),
}

/// The glyphs a frame was drawn from, kept for their drop, untimed.
enum Drawn {
    Compute {
        _lines: Vec<Vec<vello::Glyph>>,
    },
    /// `vello_hybrid`'s and `vello_cpu`'s, whose glyph is one type.
    Sparse {
        _lines: Vec<Vec<vello_cpu::Glyph>>,
    },
}

/// A block's renderer, page and frame number. It is made from a page
/// already laid out and holds no [`PageConfig`], so that no frame can lay
/// out.
pub struct BaselineFrames {
    block: TextBaselineBlock,
    page: TextPage,
    engine: Engine,
    font: FontData,
    em: f32,
    size: SurfaceSize,
    /// f, the next frame's number.
    next: u64,
    /// The last frame's glyphs, dropped in the next one's setup.
    last: Option<Drawn>,
}

/// Builds the scene of a frame on a sparse-strip context
/// (`vello_cpu::RenderContext` or `vello_hybrid::Scene`, whose calls are the
/// same): cleared, the white rectangle over the surface, then a glyph run a
/// line of `lines`.
macro_rules! encode_sparse {
    ($ctx:expr, $resources:expr, $w:expr, $lines:expr) => {{
        let (ctx, resources) = ($ctx, $resources);
        ctx.reset();
        ctx.set_transform(Affine::IDENTITY);
        ctx.set_fill_rule(Fill::NonZero);
        ctx.set_paint(WHITE);
        ctx.fill_rect(&surface_rect($w.size));
        ctx.set_paint(BLACK);
        for line in $lines {
            ctx.glyph_run(resources, $w.font)
                .font_size($w.em)
                .hint(false)
                .atlas_cache($w.atlas)
                .fill_glyphs(line.iter().copied());
        }
    }};
}

/// What a sparse-strip scene is built with besides its glyphs.
struct SparseWith<'a> {
    size: SurfaceSize,
    font: &'a FontData,
    em: f32,
    atlas: bool,
}

impl BaselineFrames {
    /// `block`'s frames of `page`, frame 0 next: the renderer made, the
    /// font's file read, nothing drawn. The surface, the em and the font are
    /// `config`'s, from which `page` was laid out; an error for synthetic
    /// glyphs, which have no glyph ids.
    pub fn new(
        block: TextBaselineBlock,
        page: TextPage,
        config: &PageConfig,
    ) -> Result<BaselineFrames, String> {
        let TextSource::Font(path) = &config.text else {
            return Err("synthetic glyphs have no glyph ids for Vello to draw".to_string());
        };
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (white, size) = (Color::WHITE, config.size);
        let engine = match block.renderer {
            VelloRenderer::Compute => Engine::Compute(Box::new(ComputeBaseline::new(white, size)?)),
            VelloRenderer::Hybrid | VelloRenderer::HybridAtlas => {
                Engine::Hybrid(Box::new(HybridBaseline::new(white, size)?))
            }
            VelloRenderer::Cpu8 | VelloRenderer::Cpu8Atlas => Engine::Cpu(Box::new(
                CpuBaseline::new(white, size, block.renderer.threads())?,
            )),
        };
        Ok(BaselineFrames {
            block,
            page,
            engine,
            // The face `TextPage` takes its glyph ids from: the file's first.
            font: FontData::new(Blob::from(data), 0),
            em: config.em_px as f32,
            size,
            next: 0,
            last: None,
        })
    }

    /// One timed frame of the page at `scroll`, to completion, without
    /// read-back: the module's rows. [`Frames::frame`] is this at
    /// [`frame_scroll`]'s scroll; a frame at another one leaves f as it is.
    fn draw_at(&mut self, scroll: f64) -> Result<FrameOut, String> {
        let with = SparseWith {
            size: self.size,
            font: &self.font,
            em: self.em,
            atlas: self.block.renderer.atlas(),
        };
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        // Each arm: `build_wall` to `built`, `encode_wall` from there to
        // `encoded`, then the render to completion.
        let (built, encoded, drawn) = match &mut self.engine {
            Engine::Compute(r) => {
                let lines = page_glyphs(&self.page, scroll, |id, x, y| vello::Glyph { id, x, y });
                let built = Instant::now();
                r.begin();
                for line in &lines {
                    r.scene
                        .draw_glyphs(&self.font)
                        .font_size(self.em)
                        .hint(false)
                        .brush(BLACK)
                        .draw(Fill::NonZero, line.iter().copied());
                }
                let encoded = Instant::now();
                r.render()?;
                (built, encoded, Drawn::Compute { _lines: lines })
            }
            Engine::Hybrid(r) => {
                let lines = sparse_glyphs(&self.page, scroll);
                let built = Instant::now();
                encode_sparse!(&mut r.scene, &mut r.resources, with, &lines);
                let encoded = Instant::now();
                r.render()?;
                (built, encoded, Drawn::Sparse { _lines: lines })
            }
            Engine::Cpu(r) => {
                let lines = sparse_glyphs(&self.page, scroll);
                let built = Instant::now();
                encode_sparse!(&mut r.ctx, &mut r.resources, with, &lines);
                r.ctx.flush();
                let encoded = Instant::now();
                r.ctx.render(&mut r.pixmap, &mut r.resources);
                (built, encoded, Drawn::Sparse { _lines: lines })
            }
        };
        let mut out = rows(t0, c0);
        let us = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e6;
        out.rows.push(("build_wall".to_string(), us(t0, built)));
        out.rows
            .push(("encode_wall".to_string(), us(built, encoded)));
        self.last = Some(drawn);
        Ok(out)
    }

    /// The last frame's pixels, premultiplied RGBA in `Target::as_bytes`'
    /// layout.
    pub fn pixels(&mut self) -> Result<Vec<u8>, String> {
        match &mut self.engine {
            Engine::Compute(r) => r.read(),
            Engine::Hybrid(r) => r.read(),
            Engine::Cpu(r) => r.read(),
        }
    }

    /// The glyph cells Vello's atlas holds; `None` where the renderer has
    /// made no atlas.
    ///
    /// Vello at 9f56470 has no accessor for it. Its public trace is the
    /// `Debug` text of `Resources` (`vello_cpu`'s and `vello_hybrid`'s): the
    /// field `glyph_resources` is `None`, or holds a `GlyphAtlas` that
    /// writes its `entry_count`. The text of `vello_cpu`'s goes on with every
    /// byte of the atlas's 4096 × 4096 pages, so the writer stops at that
    /// number.
    pub fn atlas_glyphs(&self) -> Option<u64> {
        let mut trace = AtlasTrace::default();
        // The writer ends the text with an error once it has its answer.
        let _ = match &self.engine {
            Engine::Compute(_) => return None,
            Engine::Hybrid(r) => write!(trace, "{:?}", r.resources),
            Engine::Cpu(r) => write!(trace, "{:?}", r.resources),
        };
        trace.found.flatten()
    }
}

/// `vello_hybrid`'s and `vello_cpu`'s glyphs of `page` at `scroll`.
fn sparse_glyphs(page: &TextPage, scroll: f64) -> Vec<Vec<vello_cpu::Glyph>> {
    page_glyphs(page, scroll, |id, x, y| vello_cpu::Glyph { id, x, y })
}

/// Reads `glyph_resources`' `entry_count` out of the `Debug` text of a
/// `Resources`, and stops the text there.
#[derive(Default)]
struct AtlasTrace {
    /// The text from `glyph_resources` on, or a tail in which its name may
    /// have begun.
    text: String,
    /// `Some(None)`: no atlas; `Some(Some(n))`: one of n cells.
    found: Option<Option<u64>>,
}

impl fmt::Write for AtlasTrace {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        const FIELD: &str = "glyph_resources: ";
        const COUNT: &str = "entry_count: ";
        self.text.push_str(s);
        let Some(at) = self.text.find(FIELD) else {
            let mut cut = self.text.len().saturating_sub(FIELD.len());
            while !self.text.is_char_boundary(cut) {
                cut -= 1;
            }
            self.text.drain(..cut);
            return Ok(());
        };
        let value = &self.text[at + FIELD.len()..];
        if value.starts_with("None") {
            self.found = Some(None);
        } else if let Some(at) = value.find(COUNT) {
            let count = &value[at + COUNT.len()..];
            // The number is whole once something follows it.
            if let Some(end) = count.find(|c: char| !c.is_ascii_digit()) {
                self.found = Some(count[..end].parse().ok());
            }
        }
        if self.found.is_some() {
            Err(fmt::Error)
        } else {
            Ok(())
        }
    }
}

/// `setup`: the drop of what the last frame left, untimed. `frame`: frame f
/// as the module says, timed, f one more each time.
impl Frames for BaselineFrames {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let out = self.draw_at(frame_scroll(&self.page, self.block.frame, self.next))?;
        self.next += 1;
        Ok(out)
    }
}

/// `rel` (design/020 section 2) of the frame `got` against the Exact frame
/// `exact`, RGBA bytes of black text on white: Σ |got − exact| over the
/// pixels' values, over Σ (255 − exact). A blank page's is 1, a page's one
/// line off about 2.
///
/// Errors: buffers of different lengths; a pixel of either whose red,
/// green and blue differ, as
/// [`quality_row`](super::app_counts::quality_row)'s frames; an `exact`
/// without ink.
pub fn rel(got: &[u8], exact: &[u8]) -> Result<f64, String> {
    if got.len() != exact.len() || !got.len().is_multiple_of(4) {
        return Err(format!(
            "a frame of {} bytes against the Exact frame's {}",
            got.len(),
            exact.len()
        ));
    }
    let (mut diff, mut ink) = (0u64, 0u64);
    let pixels = got.as_chunks::<4>().0.iter().zip(exact.as_chunks::<4>().0);
    for (i, (g, e)) in pixels.enumerate() {
        for &[r, green, b, _] in [g, e] {
            if r != green || r != b {
                return Err(format!("pixel {i}: not grey ({r}, {green}, {b})"));
            }
        }
        diff += u64::from(g[0].abs_diff(e[0]));
        ink += u64::from(255 - e[0]);
    }
    if ink == 0 {
        return Err("the Exact frame has no ink".to_string());
    }
    Ok(diff as f64 / ink as f64)
}

/// What a unit's frames are checked against, from a page of its own.
pub struct PageCheck {
    page: TextPage,
    tile: TileSize,
    /// `cpu`'s Exact frame at scroll 0.
    exact: Vec<u8>,
    /// Twice `rel` of `Glyph { phases: 4 }` at scroll 0: the most a frame's
    /// may be.
    bound: f64,
}

impl PageCheck {
    /// Lays out `config`'s page and takes its bound.
    pub fn new(config: &PageConfig, tile: TileSize) -> Result<PageCheck, String> {
        let mut page = TextPage::new(config.clone()).map_err(|e| format!("the page: {e:?}"))?;
        let exact = cpu_bytes(&page.scene(Placement::Exact, 0.0, 1).0, tile)?;
        let glyph = cpu_bytes(&page.scene(GLYPH, 0.0, 1).0, tile)?;
        let bound = 2.0 * rel(&glyph, &exact)?;
        Ok(PageCheck {
            page,
            tile,
            exact,
            bound,
        })
    }

    /// The most a frame's `rel` may be.
    pub fn bound(&self) -> f64 {
        self.bound
    }

    /// [`rel`] of `got` against `cpu`'s Exact frame at `scroll`, a multiple
    /// of 1/4 px.
    pub fn rel_at(&mut self, got: &[u8], scroll: f64) -> Result<f64, String> {
        if scroll == 0.0 {
            return rel(got, &self.exact);
        }
        if (4.0 * scroll).fract() != 0.0 {
            return Err(format!("a scroll of {scroll} px, no multiple of 1/4"));
        }
        let (scene, _) = self.page.scene(Placement::Exact, scroll, 4);
        rel(got, &cpu_bytes(&scene, self.tile)?)
    }

    /// The check of a `full` frame `got`: its `rel` at scroll 0, or an error
    /// that gives it and the bound when it is above the bound or no number.
    pub fn full(&mut self, got: &[u8]) -> Result<f64, String> {
        let rel = self.rel_at(got, 0.0)?;
        if rel <= self.bound {
            Ok(rel)
        } else {
            Err(format!(
                "the page differs from cpu's Exact frame: rel {rel:.6}, above {:.6}, twice \
                 Glyph's at four phases",
                self.bound
            ))
        }
    }
}

/// `w`, no frame of it drawn yet, after its check against `check` (section
/// 4; the module docs), with its items: an error naming `name` when frame 0
/// is above the bound, when an atlas renderer holds no atlas, and when one
/// without holds one.
pub fn baseline_checked(
    mut w: BaselineFrames,
    check: &mut PageCheck,
    name: &str,
) -> Result<(BaselineFrames, Vec<(String, String)>), String> {
    let fail = |e: String| format!("{name}: {e}");
    let shown = |w: &mut BaselineFrames| -> Result<Vec<u8>, String> {
        w.setup()?;
        w.frame()?;
        w.pixels()
    };
    let block = w.block;
    let got = shown(&mut w).map_err(fail)?;
    let mut rels = vec![check.full(&got).map_err(fail)?];
    if block.frame == VelloFrame::ScrollFrac {
        rels.clear();
        for f in 1..=4 {
            let got = shown(&mut w).map_err(fail)?;
            let scroll = frame_scroll(&w.page, block.frame, f);
            rels.push(check.rel_at(&got, scroll).map_err(fail)?);
        }
    }
    let held = w.atlas_glyphs();
    if block.renderer.atlas() != held.is_some_and(|n| n > 0) {
        return Err(fail(format!(
            "the atlas's glyphs: {held:?}, of a renderer {} atlas",
            if block.renderer.atlas() {
                "with an"
            } else {
                "without"
            }
        )));
    }
    let lines = w.page.runs(0.0).0;
    let glyphs: usize = lines.iter().map(|l| l.glyphs.len()).sum();
    let rels: Vec<String> = rels.iter().map(|r| format!("{r:.6}")).collect();
    let mut items = vec![
        ("rel".to_string(), rels.join(",")),
        ("rel_bound".to_string(), format!("{:.6}", check.bound())),
        ("glyphs".to_string(), glyphs.to_string()),
        ("lines".to_string(), lines.len().to_string()),
        ("threads".to_string(), block.renderer.threads().to_string()),
    ];
    if let Some(held) = held {
        items.push(("atlas_glyphs".to_string(), held.to_string()));
    }
    items.push(("note".to_string(), note(block)));
    Ok((w, items))
}

/// What a reader of `block`'s rows needs beside them.
fn note(block: TextBaselineBlock) -> String {
    let mut parts = vec!["a glyph run a line, unhinted"];
    if block.renderer.atlas() {
        parts.push("Vello's glyph atlas is highly experimental by its own comment");
    }
    if block.frame == VelloFrame::ScrollFrac {
        parts.push("the atlas drops the fraction of y, so a line stands up to 3/4 px off");
    }
    if block.renderer.threads() > 1 {
        parts.push("frame_cpu is the measuring thread's");
    }
    parts.join("; ")
}

/// The unit `text-baselines:{unit}`: its blocks on its page, back to back,
/// `b2b_samples` samples each, in the order [`ordered_blocks`](super::ordered_blocks) gives for the
/// run's rotation. An error without the corpus's Noto Sans, as `text`'s.
pub(super) fn text_baselines_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let font = noto_sans().ok_or(
        "text-baselines: the corpus has no Noto Sans, the units' font; fetch it with \
         spinext/scripts/fetch-corpus.sh",
    )?;
    let config = unit_page(unit, TextSource::Font(font))
        .ok_or_else(|| format!("no text-baselines unit {unit:?}"))?;
    let fail = |e: String| format!("text-baselines:{unit}: {e}");
    // The probe's device; each GPU renderer has a `wgpu` device of its own.
    let device = MTLCreateSystemDefaultDevice().ok_or_else(|| fail("no Metal device".into()))?;
    let mut check = PageCheck::new(&config, h.tile()).map_err(fail)?;
    let samples = h.params.b2b_samples;
    for block in ordered_blocks(text_baseline_blocks(), h.params.rotation) {
        let name = block.name(unit);
        let page = TextPage::new(config.clone()).map_err(|e| format!("{name}: {e:?}"))?;
        let w = BaselineFrames::new(block, page, &config).map_err(|e| format!("{name}: {e}"))?;
        let (mut w, items) = baseline_checked(w, &mut check, &name)?;
        h.block(name, Pace::B2b, samples, &device, &mut w, items)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
