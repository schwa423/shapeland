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
//! page up to 3/4 px off, where `scroll-kept` draws the exact quarter.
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
//! So `frame_wall` less `build_wall`, on which D-108 reads the rule for a
//! bitmap glyph cache, still holds an atlas block's phase and lookup a
//! glyph, which Spinext's `build_wall` takes out: it is the most an atlas
//! block's frame costs beside Spinext's, and `frame_wall` less both rows the
//! least.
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
//! [`Placement::Exact`](spinext_testkit::textpage::Placement::Exact), whose pens are the runs': its `rel` ([`rel`])
//! must be at most twice that of `Glyph { phases: 4 }` on the page
//! ([`PageCheck`]). Items: `rel`, for `full` frame 0's, for `scroll-frac`
//! those of the frames 1 to 4 against `cpu`'s at the same scroll, six
//! digits after the point, joined by a comma, which stop nothing; `rel_bound`; `glyphs` and `lines`, of
//! frame 0; `threads`; for an atlas `atlas_glyphs`; `note`. The timed
//! frames go on from the check's.

#![expect(
    dead_code,
    unused_variables,
    reason = "a6: skeletons; the builder removes this"
)]

use spinext_core::TileSize;
use spinext_testkit::textpage::{PageConfig, TextPage};

use super::app_counts::RatioPair;
use super::host::{FrameOut, Frames, Host};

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
    // Skeleton of a6: no pair yet, not a panic, since `run_ratios` takes
    // these beside `ratio_pairs()` and its own tests run it.
    Vec::new()
}

/// The scroll of frame `f` of `frame` on `page`: 0 for `full`,
/// (line_height + 0.25) · tri(f) for `scroll-frac`, tri over the page's
/// `extra_lines`, as `scroll-kept`.
pub fn frame_scroll(page: &TextPage, frame: VelloFrame, f: u64) -> f64 {
    todo!("a6: frame_scroll")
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
    todo!("a6: page_glyphs")
}

/// A block's renderer, page and frame number. It is made from a page
/// already laid out and holds no [`PageConfig`], so that no frame can lay
/// out.
pub struct BaselineFrames {
    block: TextBaselineBlock,
    page: TextPage,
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
        todo!("a6: BaselineFrames::new")
    }

    /// One timed frame of the page at `scroll`, to completion, without
    /// read-back: the module's rows. [`Frames::frame`] is this at
    /// [`frame_scroll`]'s scroll; a frame at another one leaves f as it is.
    fn draw_at(&mut self, scroll: f64) -> Result<FrameOut, String> {
        todo!("a6: BaselineFrames::draw_at")
    }

    /// The last frame's pixels, premultiplied RGBA in `Target::as_bytes`'
    /// layout.
    pub fn pixels(&mut self) -> Result<Vec<u8>, String> {
        todo!("a6: BaselineFrames::pixels")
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
        todo!("a6: BaselineFrames::atlas_glyphs")
    }
}

/// `setup`: the drop of what the last frame left, untimed. `frame`: frame f
/// as the module says, timed, f one more each time.
impl Frames for BaselineFrames {
    fn setup(&mut self) -> Result<(), String> {
        todo!("a6: BaselineFrames::setup")
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        todo!("a6: BaselineFrames::frame")
    }
}

/// `rel` (design/020 section 2) of the frame `got` against the Exact frame
/// `exact`, RGBA bytes of black text on white: Σ |got − exact| over the
/// pixels' values, over Σ (255 − exact). A blank page's is 1, a page's one
/// line off about 2.
///
/// Errors: buffers of different lengths; a pixel of either whose red,
/// green and blue differ, as [`quality_row`](super::app_counts::quality_row)'s frames; an `exact` without
/// ink.
pub fn rel(got: &[u8], exact: &[u8]) -> Result<f64, String> {
    todo!("a6: rel")
}

/// What a unit's frames are checked against, from a page of its own.
pub struct PageCheck {
    page: TextPage,
    tile: TileSize,
    /// Twice `rel` of `Glyph { phases: 4 }` at scroll 0: the most a frame's
    /// may be.
    bound: f64,
}

impl PageCheck {
    /// Lays out `config`'s page and takes its bound.
    pub fn new(config: &PageConfig, tile: TileSize) -> Result<PageCheck, String> {
        todo!("a6: PageCheck::new")
    }

    /// The most a frame's `rel` may be.
    pub fn bound(&self) -> f64 {
        self.bound
    }

    /// [`rel`] of `got` against `cpu`'s Exact frame at `scroll`, a multiple
    /// of 1/4 px.
    pub fn rel_at(&mut self, got: &[u8], scroll: f64) -> Result<f64, String> {
        todo!("a6: PageCheck::rel_at")
    }

    /// The check of a `full` frame `got`: its `rel` at scroll 0, or an error
    /// that gives it and the bound when it is above the bound or no number.
    pub fn full(&mut self, got: &[u8]) -> Result<f64, String> {
        todo!("a6: PageCheck::full")
    }
}

/// `w`, no frame of it drawn yet, after its check against `check` (section
/// 4; the module docs), with its items: an error naming `name` when frame 0
/// is above the bound, when an atlas renderer holds no atlas, and when one
/// without holds one.
pub fn baseline_checked(
    w: BaselineFrames,
    check: &mut PageCheck,
    name: &str,
) -> Result<(BaselineFrames, Vec<(String, String)>), String> {
    todo!("a6: baseline_checked")
}

/// The unit `text-baselines:{unit}`: its blocks on its page, back to back,
/// `b2b_samples` samples each, in the order [`ordered_blocks`](super::ordered_blocks) gives for the
/// run's rotation. An error without the corpus's Noto Sans, as `text`'s.
pub(super) fn text_baselines_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    todo!("a6: text_baselines_part")
}

#[cfg(test)]
mod tests;
