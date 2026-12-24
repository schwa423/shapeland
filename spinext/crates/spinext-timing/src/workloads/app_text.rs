// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `text` blocks (design/020 section 3): a page of body text
//! ([`TextPage`]) drawn at Glyph and at Line, on `metal` and on `simd`,
//! back to back, offscreen. A unit ([`super::TEXT_UNITS`]) carries its page and its
//! surface size ([`unit_page`]); `--size` does not apply.
//!
//! Frame f of a kind, f counting from 0 at the block's first check frame:
//!
//! | Kind | Frame f | Rasters |
//! |---|---|---|
//! | `full` | scroll 0 | every fill prepared, rasterized, released after the frame |
//! | `retained` | scroll 0 | made at set-up |
//! | `typing` | `set_typed(f odd)`; damage `keyed_damage` of the frames f − 1 and f | a fill frame f − 1 lacked is prepared and rasterized; a raster frame f does not use is released |
//! | `scroll` | scroll line_height · tri(f): one line enters a frame | as `typing` |
//! | `scroll-kept` | scroll (line_height + 0.25) · tri(f), a y phase every 1/4 px | as `typing`, but a raster is released only when its line, or its (glyph, x phase), leaves the page: up to four y phases are held |
//! | `scroll-blit` | `scroll`'s frames through `Renderer::render()` into the block's [`Target`]: the drawn lines' rows moved one line height ([`move_rows`]), then the frame rendered over two strips ([`strips`]) | as `scroll` |
//!
//! tri(f) is the triangle wave 0, 1, ..., n, n − 1, ..., 0, ... ([`tri`]),
//! n the page's `extra_lines` (64 on the units' pages).
//!
//! Frame 0 of every kind, and every frame of `full`, `retained`, `scroll`
//! and `scroll-kept`, damages the whole surface; `scroll-blit`'s from
//! frame 1 on damage the two strips. `metal` runs all six kinds,
//! `scroll-blit` with the copy back and the rest in place; `simd` runs
//! `full`, `retained`, `scroll` and `scroll-blit`: 20 blocks a unit.
//!
//! `scroll-blit`'s strips are the slot of the entering line, widened to its
//! instances' bounds, and the first kept slot at the other end, not
//! widened. On the pages of the four units every line's ink stays in its
//! slot, so there neither the widening nor the second strip repairs a
//! pixel; the second is rendered all the same and is in `strips_wall`. A
//! page whose ink leaves the drawn lines' rows at the outer edge, and not
//! the surface with them, is not repaired, nor is one whose ink reaches
//! past the neighbouring slot; [`text_checked`] refuses both
//! ([`TextFrames::unrepaired`]).
//!
//! **The timed span** holds no layout: a [`TextFrames`] is made from a
//! page already laid out. Rows, microseconds: `frame_wall`; `frame_cpu`
//! (the measuring thread's); `build_wall`, the instance list assembled
//! from the laid-out lines and the held rasters (`TextPage::scene`,
//! `SceneDesc::to_frame`); `prepare_wall`, the new fills prepared; on
//! `metal` also `gpu_flush` (the GPU time of the frame's flushes in
//! command buffers of their own, design/019 section 8) and `gpu_frame`
//! (the render's command buffer and `gpu_flush`); on `scroll-blit` also
//! `blit_wall` (the move) and `strips_wall` (the two strips' `render()`,
//! which on `metal` also flushes the entering line's fills where no early
//! flush has, waits and copies back), and the item `image_bytes`, 4 W H,
//! the bytes the block's caller keeps. Early flushes stay at the
//! renderer's default. `frame_wall` also holds what no other row
//! names: the search for the fills not held, rasterizing, the render to
//! completion and the releases. `typing`'s damage is not in the span: its
//! frames alternate between two scenes of the page, so the damages of
//! an odd and of an even frame are computed once, at the block's set-up. Nor
//! are a scroll's paths or `scroll-blit`'s strips: the `setup` before frame
//! 0 walks tri's positions once (`walk`), so no frame after it makes a path.
//! The drop of what the frame before left is untimed too, in `setup`.
//!
//! **Before timing** ([`text_checked`]), frame 0 must equal `cpu`'s byte
//! for byte and frames 1 to 3 `simd`'s; the timed frames, warm-up
//! included, go on from frame 4. Items: `pixels`, then [`TextCounts`]'
//! fields by their names over the frames 2 and 3, joined by a comma.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use objc2::Message;
use spinext_core::{
    Fill, Frame, Intermediates, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target,
    TileSize,
};
use spinext_metal::metal::MTLCreateSystemDefaultDevice;
use spinext_metal::renderer::testing::Hooks;
use spinext_metal::renderer::{InPlace, MetalRenderer};
use spinext_simd::SimdRenderer;
use spinext_testkit::multiapp::{TextSource, noto_sans};
use spinext_testkit::scene::{FillId, SceneDesc, intersect};
use spinext_testkit::textpage::{FillKind, PageConfig, Placement, RunLine, TextPage};
use spinext_testkit::workload::{InstanceKey, keyed_damage};

use super::app_counts::RatioPair;
use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::{cpu_bytes, plain_measures, prepared};
use super::{TEXT_UNITS, Unit, ordered_blocks};

/// A frame kind of the `text` blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    /// Scroll 0, every fill prepared, rasterized and released each frame.
    Full,
    /// Scroll 0, the rasters made at set-up.
    Retained,
    /// The last drawn line's last glyph drawn on odd frames only.
    Typing,
    /// One line further each frame, forth and back.
    Scroll,
    /// A line and a quarter pixel further each frame, forth and back; the
    /// rasters of a line's, or a (glyph, x phase)'s, y phases kept while it
    /// is on the page.
    ScrollKept,
    /// `Scroll`'s frames, the kept lines' pixels moved in the target and
    /// two strips rendered.
    ScrollBlit,
}

/// What draws a `text` block, as its name gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRenderer {
    /// `metal in place`.
    MetalInPlace,
    /// `metal`: `Renderer::render()`, with the copy back into the block's
    /// [`Target`].
    Metal,
    /// `simd`.
    Simd,
}

/// One block of a `text` unit.
///
/// READING: its placement is `Placement::Glyph { phases: 4 }` (Glyph; P is
/// 4 today, design/020 "Terms") or `Placement::Line`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextBlock {
    /// How glyphs become fills.
    pub placement: Placement,
    /// The frames.
    pub kind: TextKind,
    /// What draws them.
    pub renderer: TextRenderer,
}

/// What a block's last frame drew and left held, read outside the timed
/// span: the block's items.
///
/// READING: `instances` and `fills` count the white rectangle under the
/// text; `rasters_held` and `raster_bytes` are read after the frame's
/// releases (so 0 for `full`, which keeps nothing between frames) and
/// after a `flush()`, so that `raster_bytes` is exact on `metal`;
/// `candidates` and `keys_skipped` are `metal`'s hooks, so a `simd` block
/// has neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextCounts {
    /// The frame's instances.
    pub instances: u64,
    /// The distinct fills they name.
    pub fills: u64,
    /// The rasters held once the frame's releases are done.
    pub rasters_held: u64,
    /// Σ `Intermediates::bytes` over them.
    pub raster_bytes: u64,
    /// The rasters the frame made.
    pub rasters_made: u64,
    /// `key_log()`'s candidates (`metal`).
    pub candidates: Option<u64>,
    /// `keys_skipped()` (`metal`).
    pub keys_skipped: Option<u64>,
}

/// The number of phases of the blocks' Glyph placement: today's setting.
const GLYPH_PHASES: u8 = 4;

impl TextBlock {
    /// The block's name in the unit `unit` (`2k-1280x800`, ...):
    /// `text/{unit}/{glyph|line} {kind}; {metal in place|metal|simd}; b2b warm`.
    pub fn name(&self, unit: &str) -> String {
        let placement = match self.placement {
            Placement::Glyph { .. } => "glyph",
            Placement::Line => "line",
            Placement::Exact => "exact",
        };
        let kind = match self.kind {
            TextKind::Full => "full",
            TextKind::Retained => "retained",
            TextKind::Typing => "typing",
            TextKind::Scroll => "scroll",
            TextKind::ScrollKept => "scroll-kept",
            TextKind::ScrollBlit => "scroll-blit",
        };
        let renderer = match self.renderer {
            TextRenderer::MetalInPlace => "metal in place",
            TextRenderer::Metal => "metal",
            TextRenderer::Simd => "simd",
        };
        format!("text/{unit}/{placement} {kind}; {renderer}; b2b warm")
    }
}

/// The blocks of a `text` unit in the listed order (design/020 section 7;
/// a run with an odd rotation reverses it).
///
/// READING: the order is `metal`'s blocks, then `simd`'s, each by kind in
/// section 3's order, Glyph before Line; the design fixes which blocks,
/// not their order. `metal` with the copy back stands after `metal` in
/// place, so that `metal`'s kinds are in the table's order.
pub fn text_blocks() -> Vec<TextBlock> {
    use TextKind::{Full, Retained, Scroll, ScrollBlit, ScrollKept, Typing};
    let kinds: [(TextRenderer, &[TextKind]); 3] = [
        (
            TextRenderer::MetalInPlace,
            &[Full, Retained, Typing, Scroll, ScrollKept],
        ),
        (TextRenderer::Metal, &[ScrollBlit]),
        (TextRenderer::Simd, &[Full, Retained, Scroll, ScrollBlit]),
    ];
    let mut out = Vec::new();
    for (renderer, kinds) in kinds {
        for &kind in kinds {
            for placement in [
                Placement::Glyph {
                    phases: GLYPH_PHASES,
                },
                Placement::Line,
            ] {
                out.push(TextBlock {
                    placement,
                    kind,
                    renderer,
                });
            }
        }
    }
    out
}

/// Section 7's pairs within the `text` group: for each unit, Glyph over
/// Line of every kind and renderer of [`text_blocks`], on `frame_wall`.
pub(super) fn glyph_over_line() -> Vec<RatioPair> {
    let mut out = Vec::new();
    for u in TEXT_UNITS {
        let Unit::Text(unit) = u else { continue };
        for glyph in text_blocks() {
            if glyph.placement == Placement::Line {
                continue;
            }
            let line = TextBlock {
                placement: Placement::Line,
                ..glyph
            };
            out.push(RatioPair {
                num: glyph.name(unit),
                den: line.name(unit),
                rows: vec!["frame_wall".to_string()],
            });
        }
    }
    out
}

/// Section 7's pairs over `scroll`: for each unit and placement,
/// `scroll-kept` over `scroll` on `metal` in place, and `scroll-blit` over
/// `scroll` on `simd` and on `metal` (there over the block in place), on
/// `frame_wall`; and on `metal` `scroll-blit`'s `strips_wall` over
/// `scroll`'s `frame_wall`.
///
/// READING: `scroll` has no `strips_wall`, so section 7's "on `metal` also
/// `strips_wall`" is what the table of decisions says, "`strips_wall` over
/// `scroll`": the strips' render over the whole frame.
pub(super) fn over_scroll() -> Vec<RatioPair> {
    let mut out = Vec::new();
    for u in TEXT_UNITS {
        let Unit::Text(unit) = u else { continue };
        for block in text_blocks() {
            if !matches!(block.kind, TextKind::ScrollKept | TextKind::ScrollBlit) {
                continue;
            }
            let copied = block.renderer == TextRenderer::Metal;
            let scroll = TextBlock {
                kind: TextKind::Scroll,
                renderer: if copied {
                    TextRenderer::MetalInPlace
                } else {
                    block.renderer
                },
                ..block
            };
            let mut rows = vec!["frame_wall".to_string()];
            if copied {
                rows.push("strips_wall/frame_wall".to_string());
            }
            out.push(RatioPair {
                num: block.name(unit),
                den: scroll.name(unit),
                rows,
            });
        }
    }
    out
}

/// The pairs on which the rule for joining a line's glyph rasters is read
/// (design/020 "What each result decides", D-108): for each unit, the pairs
/// of [`glyph_over_line`] of `retained` and `scroll` on `metal` in place, on
/// `frame_wall` less `build_wall`.
///
/// READING: the pair stands as section 7 has it, Glyph over Line, so Line is
/// the faster by over 5% where the ratio is above 1.05.
pub(super) fn concat_rule_pairs() -> Vec<RatioPair> {
    let mut out = Vec::new();
    for u in TEXT_UNITS {
        let Unit::Text(unit) = u else { continue };
        for kind in [TextKind::Retained, TextKind::Scroll] {
            let [num, den] = [
                Placement::Glyph {
                    phases: GLYPH_PHASES,
                },
                Placement::Line,
            ]
            .map(|placement| TextBlock {
                placement,
                kind,
                renderer: TextRenderer::MetalInPlace,
            });
            out.push(RatioPair {
                num: num.name(unit),
                den: den.name(unit),
                rows: vec!["frame_wall-build_wall".to_string()],
            });
        }
    }
    out
}

/// tri(f), the triangle wave 0, 1, ..., `n`, `n` − 1, ..., 0, 1, ...: the
/// lines scrolled past at frame `f`. 0 for an `n` of 0.
pub fn tri(f: u64, n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    let at = f % (2 * n);
    at.min(2 * n - at)
}

/// Moves the pixels of `target`'s rows `rows` by `by` rows (down when
/// positive) within `rows`: row y then holds what row y − `by` held, where
/// both are in `rows`. The rows of `rows` with no such source, and every
/// row outside `rows`, keep their bytes.
pub fn move_rows(target: &mut Target, rows: Range<i32>, by: i32) {
    let size = target.size();
    let start = rows.start.max(0) as usize;
    let end = rows.end.clamp(0, size.height as i32) as usize;
    let shift = by.unsigned_abs() as usize;
    if start + shift >= end {
        return;
    }
    let (from, to) = if by > 0 {
        (start..end - shift, start + shift)
    } else {
        (start + shift..end, start)
    };
    let row = 4 * size.width as usize;
    target
        .as_bytes_mut()
        .copy_within(from.start * row..from.end * row, to * row);
}

/// The two strips `scroll-blit` renders after its move, over the surface's
/// width: first the slot the entering line takes, widened to `entering`,
/// the bounds of its instances; then the first kept slot at the other end,
/// which the move filled with ink of the leaving line that reached into
/// it. `rows` are the drawn lines' rows; with `up` the lines moved up and
/// the entering line is the last, else the first. Clipped to the surface.
///
/// READING: line j's slot is its line box, `line_height` rows from margin +
/// j · `line_height`. A strip spans the surface's width, as the move does
/// ("the drawn lines' rows"). The second strip is the slot, not widened.
pub fn strips(
    rows: Range<i32>,
    line_height: i32,
    up: bool,
    entering: Rect,
    size: SurfaceSize,
) -> [Rect; 2] {
    let first = rows.start..rows.start + line_height;
    let last = rows.end - line_height..rows.end;
    let (slot, other) = if up { (last, first) } else { (first, last) };
    let (mut y0, mut y1) = (slot.start, slot.end);
    if !entering.is_empty() {
        (y0, y1) = (y0.min(entering.y0), y1.max(entering.y1));
    }
    let strip = |y0, y1| {
        intersect(
            Rect::new(0, y0, size.width as i32, y1),
            Rect::of_surface(size),
        )
    };
    [strip(y0, y1), strip(other.start, other.end)]
}

/// The page of the unit `unit`, its glyphs from `text`; `None` for a name
/// that is no `text` unit's.
pub fn unit_page(unit: &str, text: TextSource) -> Option<PageConfig> {
    let (width, height, em_px, line_height, glyphs) = match unit {
        "2k-1280x800" => (1280, 800, 14.0, 20, 2_000),
        "8k-1920x1080" => (1920, 1080, 14.0, 20, 8_000),
        "32k-3840x2160" => (3840, 2160, 14.0, 20, 32_000),
        "8k@28-3840x2160" => (3840, 2160, 28.0, 40, 8_000),
        _ => return None,
    };
    Some(PageConfig {
        size: SurfaceSize::new(width, height),
        em_px,
        line_height,
        margin: 20,
        glyphs: Some(glyphs),
        extra_lines: 64,
        text,
        seed: 1,
    })
}

/// The scroll of `kind`'s frame `f` and its y phases to a pixel.
fn scroll_of(page: &TextPage, kind: TextKind, f: u64) -> (f64, u8) {
    let lines = tri(f, page.extra_lines() as u64) as f64;
    let line_height = f64::from(page.line_height());
    match kind {
        TextKind::Full | TextKind::Retained | TextKind::Typing => (0.0, 1),
        TextKind::Scroll | TextKind::ScrollBlit => (line_height * lines, 1),
        TextKind::ScrollKept => ((line_height + 0.25) * lines, 4),
    }
}

/// The scene of `block`'s frame `f` on `page`.
fn scene_of(page: &mut TextPage, block: TextBlock, f: u64) -> (SceneDesc, Vec<InstanceKey>) {
    if block.kind == TextKind::Typing {
        page.set_typed(f % 2 == 1);
    }
    let (scroll, y_phases) = scroll_of(page, block.kind, f);
    page.scene(block.placement, scroll, y_phases)
}

/// The rows of the drawn lines' slots.
fn line_rows(page: &TextPage) -> Range<i32> {
    let top = page.margin();
    top..top + page.lines() as i32 * page.line_height()
}

/// The bounds of the instances `of` of `scene`, clipped to the surface.
fn bounds_of(scene: &SceneDesc, of: Range<usize>) -> Rect {
    of.map(|k| scene.instance_bounds(k))
        .filter(|r| !r.is_empty())
        .reduce(|a, b| {
            Rect::new(
                a.x0.min(b.x0),
                a.y0.min(b.y0),
                a.x1.max(b.x1),
                a.y1.max(b.y1),
            )
        })
        .unwrap_or_default()
}

/// A block's renderer and the target it renders into.
enum Engine {
    /// `metal` in place, whose target is its own.
    InPlace(Box<MetalRenderer>),
    /// `metal` with the copy back into the block's target, made at the
    /// first frame.
    Metal(Box<MetalRenderer>, Option<Target>),
    /// `simd` and the block's target, made at the first frame.
    Simd(SimdRenderer, Option<Target>),
}

impl Engine {
    fn renderer(&mut self) -> &mut dyn Renderer {
        match self {
            Engine::InPlace(r) | Engine::Metal(r, _) => r.as_mut(),
            Engine::Simd(r, _) => r,
        }
    }

    /// The renderer of a `metal` block, in place or not.
    fn metal(&mut self) -> Option<&mut MetalRenderer> {
        match self {
            Engine::InPlace(r) | Engine::Metal(r, _) => Some(r),
            Engine::Simd(..) => None,
        }
    }

    /// The exact bytes of a held raster (after a `flush()` on `metal`).
    fn bytes(&self, id: RasterId) -> Result<u64, String> {
        let b = match self {
            Engine::InPlace(r) | Engine::Metal(r, _) => r.bytes(id),
            Engine::Simd(r, _) => r.bytes(id),
        }
        .map_err(|e| format!("bytes: {e:?}"))?;
        if !b.exact {
            return Err(format!("raster {id:?}: a bound of its bytes, not the size"));
        }
        Ok(b.bytes)
    }
}

/// What a frame leaves for its reads and its drop, both untimed.
struct Drawn {
    scene: SceneDesc,
    /// The rasters it made.
    made: u64,
    /// `metal`'s render, complete.
    token: Option<InPlace>,
    _frame: Frame,
    _prepared: Vec<PreparedFill>,
}

/// A block's renderer, page, rasters and frame number.
///
/// It is made from a page already laid out, and holds no [`PageConfig`],
/// so that no frame can lay out.
pub struct TextFrames {
    block: TextBlock,
    page: TextPage,
    tile: TileSize,
    engine: Engine,
    /// The rasters held between frames, by fill.
    held: BTreeMap<FillId, RasterId>,
    /// f, the next frame's number.
    next: u64,
    /// The last frame's damage.
    damage: Vec<Rect>,
    /// `typing`: `keyed_damage` of the frames f − 1 and f for an even f and
    /// for an odd one, at f % 2; empty for the other kinds.
    typing: [Vec<Rect>; 2],
    /// `scroll-blit`: the [`strips`] of a frame at the position tri(f), at
    /// [tri(f)][whether the lines moved up]; empty for the other kinds and
    /// before the walk.
    strips: Vec<[[Rect; 2]; 2]>,
    /// `scroll-kept`: what each fill draws; empty as `strips`.
    kinds: BTreeMap<FillId, FillKind>,
    /// `scroll-blit`: the first position at which the strips may leave a
    /// wrong pixel, and why.
    unrepaired: Option<String>,
    /// The last frame, dropped in the next one's setup.
    last: Option<Drawn>,
}

/// `fills` prepared by the crate's `prepare`, in order.
fn prepare_fills(fills: &[(FillId, Arc<Fill>)]) -> Result<Vec<PreparedFill>, String> {
    fills
        .iter()
        .map(|(id, fill)| spinext_core::prepare(fill).map_err(|e| format!("prepare {id}: {e:?}")))
        .collect()
}

impl TextFrames {
    /// `block`'s frames of `page` at tile size `tile`, frame 0 next: the
    /// renderer made, `retained`'s rasters made, nothing drawn.
    pub fn new(block: TextBlock, page: TextPage, tile: TileSize) -> Result<TextFrames, String> {
        let metal = || -> Result<Box<MetalRenderer>, String> {
            let mut r = MetalRenderer::new().ok_or("no Metal device")?;
            r.set_probe(false)?;
            Ok(Box::new(r))
        };
        let engine = match block.renderer {
            TextRenderer::MetalInPlace => Engine::InPlace(metal()?),
            TextRenderer::Metal => Engine::Metal(metal()?, None),
            TextRenderer::Simd => Engine::Simd(SimdRenderer::new(), None),
        };
        let mut w = TextFrames {
            block,
            page,
            tile,
            engine,
            held: BTreeMap::new(),
            next: 0,
            damage: Vec::new(),
            typing: [Vec::new(), Vec::new()],
            strips: Vec::new(),
            kinds: BTreeMap::new(),
            unrepaired: None,
            last: None,
        };
        if block.kind == TextKind::Retained {
            let (scene, _) = scene_of(&mut w.page, block, 0);
            let fills = w.missing(&scene);
            w.rasterize(&fills, &prepare_fills(&fills)?)?;
            if let Some(r) = w.engine.metal() {
                r.flush();
            }
        }
        if block.kind == TextKind::Typing {
            let [even, odd] = [0, 1].map(|f| scene_of(&mut w.page, block, f));
            w.typing = [
                keyed_damage(&odd.0, &odd.1, &even.0, &even.1),
                keyed_damage(&even.0, &even.1, &odd.0, &odd.1),
            ];
        }
        Ok(w)
    }

    /// Draws up the scene at each of tri's positions once, so that the page
    /// has made every path the frames draw, and keeps what the kind reads
    /// of them: `scroll-blit`'s strips, `scroll-kept`'s fill kinds. Untimed.
    fn walk(&mut self) {
        let blit = self.block.kind == TextKind::ScrollBlit;
        self.strips.clear();
        for at in 0..=self.page.extra_lines() as u64 {
            // tri(f) = f up to its first turn.
            let (scene, _) = scene_of(&mut self.page, self.block, at);
            if blit {
                let strips = self.strips_at(at, &scene);
                self.strips.push(strips);
            }
        }
        if self.block.kind == TextKind::ScrollKept {
            self.kinds = self.page.fill_kinds();
        }
    }

    /// The strips of a frame at position `at`, of scene `scene`, the lines
    /// moved down and moved up; notes in `unrepaired` when they do not
    /// repair every pixel.
    fn strips_at(&mut self, at: u64, scene: &SceneDesc) -> [[Rect; 2]; 2] {
        let page = &self.page;
        let (rows, lh) = (line_rows(page), page.line_height());
        let lines = page.runs(scroll_of(page, self.block.kind, at).0).0;
        // The instances of a line: Line's one, or its glyphs. The white
        // rectangle is instance 0.
        let of_line = |l: Option<&RunLine>| match (self.block.placement, l) {
            (_, None) => 0,
            (Placement::Glyph { .. }, Some(l)) => l.glyphs.len(),
            (Placement::Line | Placement::Exact, Some(_)) => 1,
        };
        let n = scene.frame.instances.len();
        let first = bounds_of(scene, 1..1 + of_line(lines.first()));
        let last = bounds_of(scene, n - of_line(lines.last())..n);
        let all = bounds_of(scene, 1..n);
        // An empty rectangle, (0, 0, 0, 0), is a blank line's.
        let why = if !all.is_empty() && (all.y0 < rows.start || all.y1 > rows.end) {
            Some("ink may leave the drawn lines' rows")
        } else if (!first.is_empty() && first.y1 > rows.start + 2 * lh)
            || (!last.is_empty() && last.y0 < rows.end - 2 * lh)
        {
            Some("ink may reach past the neighbouring line's slot")
        } else {
            None
        };
        if let (None, Some(why)) = (&self.unrepaired, why) {
            self.unrepaired = Some(format!("{at} lines on, {why}"));
        }
        let size = scene.frame.size;
        [
            strips(rows.clone(), lh, false, first, size),
            strips(rows, lh, true, last, size),
        ]
    }

    /// Why `scroll-blit`'s move and two strips may not give `scroll`'s
    /// frames on this page, by its instances' bounds at every position of
    /// tri: ink on the surface outside the drawn lines' rows, or past the
    /// slot beside its line's. `None` where they do, for another kind, and
    /// before the first `setup`.
    pub fn unrepaired(&self) -> Option<&str> {
        self.unrepaired.as_deref()
    }

    /// The fills of `scene` with no raster held.
    fn missing(&self, scene: &SceneDesc) -> Vec<(FillId, Arc<Fill>)> {
        scene
            .fills
            .iter()
            .filter(|(id, _)| !self.held.contains_key(id))
            .map(|(id, fill)| (*id, fill.clone()))
            .collect()
    }

    /// Rasterizes `prepared`, the prepared `fills`, and holds the rasters.
    fn rasterize(
        &mut self,
        fills: &[(FillId, Arc<Fill>)],
        prepared: &[PreparedFill],
    ) -> Result<(), String> {
        let rasters = self
            .engine
            .renderer()
            .rasterize_all(prepared)
            .map_err(|e| format!("rasterize: {e:?}"))?;
        self.held
            .extend(fills.iter().map(|(id, _)| *id).zip(rasters));
        Ok(())
    }

    /// The releases after a frame of `scene`, as the kind has them.
    fn release(&mut self, scene: &SceneDesc) -> Result<(), String> {
        let stale: Vec<FillId> = match self.block.kind {
            TextKind::Full => self.held.keys().copied().collect(),
            TextKind::Retained => Vec::new(),
            TextKind::Typing | TextKind::Scroll | TextKind::ScrollBlit => self
                .held
                .keys()
                .filter(|id| !scene.fills.contains_key(id))
                .copied()
                .collect(),
            TextKind::ScrollKept => {
                let present: BTreeSet<FillKind> =
                    scene.fills.keys().map(|id| self.kinds[id]).collect();
                self.held
                    .keys()
                    .filter(|id| !present.contains(&self.kinds[*id]))
                    .copied()
                    .collect()
            }
        };
        for id in stale {
            if let Some(raster) = self.held.remove(&id) {
                self.engine
                    .renderer()
                    .release(raster)
                    .map_err(|e| format!("release: {e:?}"))?;
            }
        }
        Ok(())
    }

    /// The last frame's pixels, `Target::as_bytes`' layout; empty before
    /// the first frame.
    pub fn pixels(&self) -> Vec<u8> {
        match &self.engine {
            Engine::InPlace(_) => self
                .last
                .as_ref()
                .and_then(|l| l.token.as_ref())
                .map(InPlace::pixels),
            Engine::Metal(_, target) | Engine::Simd(_, target) => {
                target.as_ref().map(|t| t.as_bytes().to_vec())
            }
        }
        .unwrap_or_default()
    }

    /// The damage the last frame was rendered with.
    pub fn damage(&self) -> &[Rect] {
        &self.damage
    }

    /// The last frame's counts.
    pub fn counts(&mut self) -> Result<TextCounts, String> {
        let last = self.last.as_ref().ok_or("no frame drawn")?;
        let mut c = TextCounts {
            instances: last.scene.frame.instances.len() as u64,
            fills: last.scene.fills.len() as u64,
            rasters_held: self.held.len() as u64,
            rasters_made: last.made,
            ..TextCounts::default()
        };
        if let Some(r) = self.engine.metal() {
            c.candidates = Some(r.key_log().candidates);
            c.keys_skipped = Some(r.keys_skipped());
            r.flush();
        }
        for &raster in self.held.values() {
            c.raster_bytes += self.engine.bytes(raster)?;
        }
        Ok(c)
    }

    /// The target the block renders into and the next frame starts from,
    /// once a frame is drawn: of a `simd` block and of a `metal` one with
    /// the copy back; `None` in place, where it is the renderer's.
    pub fn target_mut(&mut self) -> Option<&mut Target> {
        match &mut self.engine {
            Engine::InPlace(_) => None,
            Engine::Metal(_, target) | Engine::Simd(_, target) => target.as_mut(),
        }
    }

    /// The renderer of a `metal` block, in place or not.
    pub fn metal(&mut self) -> Option<&mut MetalRenderer> {
        self.engine.metal()
    }
}

/// `setup`: work before a frame that is no part of it. `frame`: frame f
/// as the module says, timed, f one more each time.
impl Frames for TextFrames {
    fn make_trace_buffers(&self) {
        if let Engine::Simd(r, _) = &self.engine {
            r.make_trace_buffers();
        }
    }

    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        let scrolls = matches!(
            self.block.kind,
            TextKind::Scroll | TextKind::ScrollKept | TextKind::ScrollBlit
        );
        if scrolls && self.next == 0 {
            self.walk();
        }
        // Entries of the set-up's flushes and of the counts' are not the
        // frame's.
        if let Some(r) = self.engine.metal() {
            r.take_flush_times();
        }
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let (mut scene, _) = scene_of(&mut self.page, self.block, self.next);
        let t1 = Instant::now();
        // The rows a `scroll-blit` frame moves, and by how many.
        let mut moved = None;
        self.damage = match self.block.kind {
            TextKind::Typing if self.next > 0 => self.typing[(self.next % 2) as usize].clone(),
            TextKind::ScrollBlit if self.next > 0 => {
                let n = self.page.extra_lines() as u64;
                let (from, to) = (tri(self.next - 1, n), tri(self.next, n));
                let lines = from as i32 - to as i32;
                moved = Some((line_rows(&self.page), lines * self.page.line_height()));
                self.strips[to as usize][usize::from(to > from)].to_vec()
            }
            _ => vec![Rect::of_surface(scene.frame.size)],
        };
        scene.frame.damage.clone_from(&self.damage);
        let fills = self.missing(&scene);
        let t2 = Instant::now();
        let prepared = prepare_fills(&fills)?;
        let t3 = Instant::now();
        self.rasterize(&fills, &prepared)?;
        let t4 = Instant::now();
        let frame = scene
            .to_frame(&self.held)
            .map_err(|f| format!("no raster for {f:?}"))?;
        let t5 = Instant::now();
        let failed = |e| format!("render: {e:?}");
        let mut token = None;
        let into: Option<(&mut dyn Renderer, &mut Option<Target>)> = match &mut self.engine {
            Engine::InPlace(r) => {
                let t = r
                    .render_in_place(&frame, self.tile, &frame.damage)
                    .map_err(failed)?;
                t.wait();
                token = Some(t);
                None
            }
            Engine::Metal(r, target) => Some((r.as_mut(), target)),
            Engine::Simd(r, target) => Some((r, target)),
        };
        let us = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e6;
        let (mut blit_wall, mut strips_wall) = (0.0, 0.0);
        if let Some((renderer, target)) = into {
            let target = target.get_or_insert_with(|| Target::new(frame.size));
            let b0 = Instant::now();
            if let Some((rows, by)) = moved {
                move_rows(target, rows, by);
            }
            let b1 = Instant::now();
            renderer.render(&frame, self.tile, target).map_err(failed)?;
            (blit_wall, strips_wall) = (us(b0, b1), us(b1, Instant::now()));
        }
        self.release(&scene)?;
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.next += 1;
        self.last = Some(Drawn {
            scene,
            made: prepared.len() as u64,
            token,
            _frame: frame,
            _prepared: prepared,
        });
        let mut out = FrameOut {
            rows: vec![
                ("frame_wall".to_string(), wall),
                ("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3),
                ("build_wall".to_string(), us(t0, t1) + us(t4, t5)),
                ("prepare_wall".to_string(), us(t2, t3)),
            ],
            gpu: None,
            traced: None,
        };
        if self.block.kind == TextKind::ScrollBlit {
            out.rows.push(("blit_wall".to_string(), blit_wall));
            out.rows.push(("strips_wall".to_string(), strips_wall));
        }
        if let Some(r) = self.engine.metal() {
            let render = plain_measures(r);
            let gpu_cb: f64 = render.rows.iter().map(|(_, v)| v).sum();
            let gpu_flush = r
                .take_flush_times()
                .iter()
                .fold(0.0, |s, e| s + (e.gpu_end - e.gpu_start))
                * 1e6;
            out.rows.push(("gpu_flush".to_string(), gpu_flush));
            out.rows.push(("gpu_frame".to_string(), gpu_cb + gpu_flush));
            out.gpu = render.gpu;
        }
        Ok(out)
    }
}

/// `desc`'s frame on a new `simd`, into a new target.
fn simd_bytes(desc: &SceneDesc, tile: TileSize) -> Result<Vec<u8>, String> {
    let (ids, list) = prepared(desc)?;
    let mut simd = SimdRenderer::new();
    let rasters = simd
        .rasterize_all(&list)
        .map_err(|e| format!("simd: {e:?}"))?;
    let frame = desc
        .to_frame(&ids.into_iter().zip(rasters).collect())
        .map_err(|f| format!("no raster for {f:?}"))?;
    let mut target = Target::new(frame.size);
    simd.render(&frame, tile, &mut target)
        .map_err(|e| format!("simd: {e:?}"))?;
    Ok(target.into_bytes())
}

/// `counts` as items, by the fields' names, a frame's values joined by a
/// comma; a hook the block's renderer has not gives none.
fn count_items(counts: &[TextCounts]) -> Vec<(String, String)> {
    type Field = (&'static str, fn(&TextCounts) -> Option<u64>);
    let fields: [Field; 7] = [
        ("instances", |c| Some(c.instances)),
        ("fills", |c| Some(c.fills)),
        ("rasters_held", |c| Some(c.rasters_held)),
        ("raster_bytes", |c| Some(c.raster_bytes)),
        ("rasters_made", |c| Some(c.rasters_made)),
        ("candidates", |c| c.candidates),
        ("keys_skipped", |c| c.keys_skipped),
    ];
    fields
        .into_iter()
        .filter_map(|(k, get)| {
            let values: Option<Vec<String>> = counts
                .iter()
                .map(|c| get(c).map(|v| v.to_string()))
                .collect();
            Some((k.to_string(), values?.join(",")))
        })
        .collect()
}

/// `block` (named `name` in errors) on the page `config` after its check:
/// frame 0 equal to `cpu`'s, frames 1 to 3 to `simd`'s, byte for byte;
/// its frames, frame 4 next, and its items. An error when a frame
/// differs, and when `scroll-blit` would not repair the page at some
/// position of tri ([`TextFrames::unrepaired`]): the four frames only go
/// on, and show no fault of a later line or of the way back.
///
/// The reference frames come from a page of their own, laid out from
/// `config` too, and are whole frames on a new renderer.
pub fn text_checked(
    block: TextBlock,
    name: &str,
    config: &PageConfig,
    tile: TileSize,
) -> Result<(TextFrames, Vec<(String, String)>), String> {
    let fail = |e: String| format!("{name}: {e}");
    let lay_out = || TextPage::new(config.clone()).map_err(|e| fail(format!("the page: {e:?}")));
    let mut reference = lay_out()?;
    let mut w = TextFrames::new(block, lay_out()?, tile).map_err(fail)?;
    let mut counts = Vec::new();
    for f in 0..4 {
        w.setup().map_err(fail)?;
        w.frame().map_err(fail)?;
        let (scene, _) = scene_of(&mut reference, block, f);
        let (by, want) = if f == 0 {
            ("cpu", cpu_bytes(&scene, tile))
        } else {
            ("simd", simd_bytes(&scene, tile))
        };
        let (got, want) = (w.pixels(), want.map_err(fail)?);
        if got != want {
            let at = got.iter().zip(&want).position(|(a, b)| a != b);
            return Err(fail(format!(
                "frame {f} differs from {by}'s at pixel {}",
                at.unwrap_or(0) / 4
            )));
        }
        if f >= 2 {
            counts.push(w.counts().map_err(fail)?);
        }
    }
    if let Some(why) = w.unrepaired() {
        return Err(fail(format!("the strips do not repair this page: {why}")));
    }
    let mut items = vec![(
        "pixels".to_string(),
        "frame 0 equal to cpu's, frames 1 to 3 to simd's".to_string(),
    )];
    items.extend(count_items(&counts));
    if block.kind == TextKind::ScrollBlit {
        let (w, h) = (u64::from(config.size.width), u64::from(config.size.height));
        items.push(("image_bytes".to_string(), (4 * w * h).to_string()));
    }
    if let Engine::Simd(r, _) = &w.engine {
        items.push((
            "note".to_string(),
            format!(
                "simd at {} threads; frame_cpu is the measuring thread's",
                r.threads()
            ),
        ));
    }
    Ok((w, items))
}

/// Runs `listed` on the page `config` under the unit name `unit`, in the
/// order `ordered_blocks` gives for the run's rotation, back to back,
/// `b2b_samples` samples each.
fn run_blocks(
    h: &mut Host<'_>,
    unit: &str,
    config: &PageConfig,
    listed: Vec<TextBlock>,
) -> Result<(), String> {
    let samples = h.params.b2b_samples;
    for block in ordered_blocks(listed, h.params.rotation) {
        let name = block.name(unit);
        let (mut w, items) = text_checked(block, &name, config, h.tile())?;
        let device = match w.metal() {
            Some(r) => r.device().retain(),
            None => {
                MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{name}: no Metal device"))?
            }
        };
        h.block(name, Pace::B2b, samples, &device, &mut w, items)?;
    }
    Ok(())
}

/// The unit `text:{unit}`: its blocks on its page. An error without the
/// corpus's Noto Sans, as the `typing` units.
pub(super) fn text_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    // The tests' unit: a small page and three blocks, so that a whole run
    // is short.
    #[cfg(test)]
    if unit == tests::UNIT {
        return run_blocks(h, unit, &tests::page_config(), tests::LISTED.to_vec());
    }
    let font = noto_sans().ok_or(
        "text: the corpus has no Noto Sans, the units' font; fetch it with \
         spinext/scripts/fetch-corpus.sh",
    )?;
    let config =
        unit_page(unit, TextSource::Font(font)).ok_or_else(|| format!("no text unit {unit:?}"))?;
    run_blocks(h, unit, &config, text_blocks())
}

#[cfg(test)]
mod tests {
    //! The pages are 208 × 120 at 14 px, of 84 synthetic glyphs in four
    //! lines or 47 in two ([`config`]), not a unit's 2,000 to 32,000;
    //! tests that need a Metal device run only with
    //! `SPINEXT_REQUIRE_METAL=1`.

    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use spinext_core::{Fill, Intermediates, Renderer, SurfaceSize};
    use spinext_cpu::CpuRenderer;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_testkit::conformance::{REQUIRE_CORPUS_VAR, corpus_required};
    use spinext_testkit::scene::{FillId, SceneDesc};
    use spinext_testkit::workload::{InstanceKey, keyed_damage};

    use super::*;
    use crate::run::{RunArgs, execute};
    use crate::tsv::{RunsFile, SamplesFile, SummaryFile};
    use crate::workloads::app_counts::ratio_pairs;
    use crate::workloads::stages::cpu_bytes;
    use crate::workloads::{Params, Profile, TEXT_UNITS, Unit};
    mod scroll;

    const TILE: TileSize = TileSize::T16;
    const GLYPH: Placement = Placement::Glyph { phases: 4 };

    const fn block(placement: Placement, kind: TextKind, renderer: TextRenderer) -> TextBlock {
        TextBlock {
            placement,
            kind,
            renderer,
        }
    }

    /// Step a4's ten blocks of a unit with their names after
    /// `text/{unit}/`, in the listed order (READING of [`text_blocks`]).
    const A4: [(TextBlock, &str); 10] = {
        use TextKind::{Full, Retained, Typing};
        use TextRenderer::{MetalInPlace as Metal, Simd};
        const LINE: Placement = Placement::Line;
        [
            (
                block(GLYPH, Full, Metal),
                "glyph full; metal in place; b2b warm",
            ),
            (
                block(LINE, Full, Metal),
                "line full; metal in place; b2b warm",
            ),
            (
                block(GLYPH, Retained, Metal),
                "glyph retained; metal in place; b2b warm",
            ),
            (
                block(LINE, Retained, Metal),
                "line retained; metal in place; b2b warm",
            ),
            (
                block(GLYPH, Typing, Metal),
                "glyph typing; metal in place; b2b warm",
            ),
            (
                block(LINE, Typing, Metal),
                "line typing; metal in place; b2b warm",
            ),
            (block(GLYPH, Full, Simd), "glyph full; simd; b2b warm"),
            (block(LINE, Full, Simd), "line full; simd; b2b warm"),
            (
                block(GLYPH, Retained, Simd),
                "glyph retained; simd; b2b warm",
            ),
            (block(LINE, Retained, Simd), "line retained; simd; b2b warm"),
        ]
    };

    /// The unit `text_part` runs under test: [`page_config`]'s page, the
    /// blocks [`LISTED`].
    pub(super) const UNIT: &str = "test-208x120";

    /// The test unit's blocks: three, so that a reversal is no rotation.
    pub(super) const LISTED: [TextBlock; 3] = [A4[4].0, A4[1].0, A4[8].0];

    /// A small page whose drawn lines hold at least `glyphs` glyphs.
    fn config(glyphs: usize) -> PageConfig {
        PageConfig {
            size: SurfaceSize::new(208, 120),
            em_px: 14.0,
            line_height: 20,
            margin: 7,
            glyphs: Some(glyphs),
            extra_lines: 2,
            text: TextSource::Synthetic,
            seed: 1,
        }
    }

    /// The page whose last drawn glyph's (glyph, phase) another instance
    /// of the page shares, as [`last_glyph_shared`] checks.
    pub(super) fn page_config() -> PageConfig {
        config(SHARED)
    }

    /// Glyphs asked of the page of [`page_config`].
    const SHARED: usize = 68;
    /// Glyphs asked of a page whose last glyph's (glyph, phase) no other
    /// instance shares.
    const UNIQUE: usize = 28;

    fn page(c: &PageConfig) -> TextPage {
        TextPage::new(c.clone()).expect("the page")
    }

    /// Frame f of `kind` at `placement` as section 3's table states it,
    /// from a page of the test's own: its scene (whole-surface damage) and
    /// keys.
    struct Reference {
        page: TextPage,
        block: TextBlock,
        /// The exact bytes of each fill's raster seen so far.
        bytes: BTreeMap<FillId, u64>,
        /// What gives a `metal` block's bytes.
        metal: Option<MetalRenderer>,
    }

    /// The exact `Intermediates::bytes` of `fill`'s raster on a renderer
    /// of `metal`'s, or on `cpu`: `simd` holds what `cpu` does; `metal`
    /// keeps row starts for rows without entries too (D-68), so it is
    /// asked itself.
    fn exact_bytes(fill: &Fill, metal: Option<&mut MetalRenderer>) -> u64 {
        let p = spinext_core::prepare(fill).expect("prepare");
        let b = if let Some(r) = metal {
            let id = r.rasterize(&p).expect("rasterize");
            r.flush();
            r.bytes(id).expect("held")
        } else {
            let mut r = CpuRenderer::new();
            let id = r.rasterize(&p).expect("rasterize");
            r.bytes(id).expect("held")
        };
        assert!(b.exact, "a bound, not the bytes");
        b.bytes
    }

    impl Reference {
        fn new(c: &PageConfig, b: &TextBlock) -> Reference {
            Reference {
                page: page(c),
                block: *b,
                bytes: BTreeMap::new(),
                metal: (b.renderer == TextRenderer::MetalInPlace)
                    .then(|| MetalRenderer::new().expect("a Metal device")),
            }
        }

        fn frame(&mut self, f: u32) -> (SceneDesc, Vec<InstanceKey>) {
            if self.block.kind == TextKind::Typing {
                self.page.set_typed(f % 2 == 1);
            }
            self.page.scene(self.block.placement, 0.0, 1)
        }

        /// The fills of frame `f` and Σ of their rasters' exact bytes.
        fn fill_bytes(&mut self, f: u32) -> (BTreeSet<FillId>, u64) {
            let (scene, _) = self.frame(f);
            let (bytes, metal) = (&mut self.bytes, &mut self.metal);
            let sum = scene
                .fills
                .iter()
                .map(|(id, fill)| {
                    *bytes
                        .entry(*id)
                        .or_insert_with(|| exact_bytes(fill, metal.as_mut()))
                })
                .sum();
            (scene.fills.keys().copied().collect(), sum)
        }
    }

    fn gpu(test: &str) -> bool {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
            return false;
        }
        true
    }

    /// Step a4's blocks on `renderer`.
    fn blocks_on(renderer: TextRenderer) -> impl Iterator<Item = (TextBlock, &'static str)> {
        A4.into_iter().filter(move |(b, _)| b.renderer == renderer)
    }

    /// One frame as the host runs it: `setup`, then `frame`.
    #[track_caller]
    fn step(w: &mut TextFrames, what: &str) -> FrameOut {
        w.setup().unwrap_or_else(|e| panic!("{what}: setup: {e}"));
        w.frame().unwrap_or_else(|e| panic!("{what}: frame: {e}"))
    }

    // ------------------------------------------- names, pages and pairs

    /// A unit's blocks of step a4 and their names, for every unit: the ten
    /// of section 3 (`metal in place` with all three kinds, `simd` without
    /// `typing`), each once, in [`text_blocks`]' order. Later steps' kinds
    /// (`scroll...`) are left out of the comparison.
    ///
    /// Catches: `typing` on `simd`; a renderer named `metal` where the
    /// frame is drawn in place; Glyph at another number of phases; a name
    /// without its unit.
    #[test]
    fn the_blocks_and_their_names() {
        for u in TEXT_UNITS {
            let Unit::Text(unit) = u else { panic!("{u:?}") };
            let listed = text_blocks();
            let got: Vec<(TextBlock, String)> = listed
                .iter()
                .map(|b| (*b, b.name(unit)))
                .filter(|(_, n)| !n.contains(" scroll"))
                .collect();
            let want: Vec<(TextBlock, String)> = A4
                .iter()
                .map(|(b, n)| (*b, format!("text/{unit}/{n}")))
                .collect();
            assert_eq!(got, want);
            let names: BTreeSet<String> = listed.iter().map(|b| b.name(unit)).collect();
            assert_eq!(names.len(), listed.len(), "a name twice");
        }
    }

    /// The four units' pages are section 3's: em 14, line height 20 (the
    /// `@28` unit's 28 and 40), margin 20, 2,000, 8,000 and 32,000 glyphs,
    /// 64 extra lines, seed 1, the surface the name gives; any other name
    /// is no page.
    ///
    /// Catches: the `@28` unit at 14 px; `--size`'s surface for the
    /// unit's; K taken as 1,024; the lines as many as fit.
    #[test]
    fn the_units_pages() {
        let want = |w, h, em, lh, n| PageConfig {
            size: SurfaceSize::new(w, h),
            em_px: em,
            line_height: lh,
            margin: 20,
            glyphs: Some(n),
            extra_lines: 64,
            text: TextSource::Synthetic,
            seed: 1,
        };
        for (unit, c) in [
            ("2k-1280x800", want(1280, 800, 14.0, 20, 2_000)),
            ("8k-1920x1080", want(1920, 1080, 14.0, 20, 8_000)),
            ("32k-3840x2160", want(3840, 2160, 14.0, 20, 32_000)),
            ("8k@28-3840x2160", want(3840, 2160, 28.0, 40, 8_000)),
        ] {
            assert_eq!(unit_page(unit, TextSource::Synthetic), Some(c), "{unit}");
        }
        for no in ["", "2k", "2k-1280x801", "text:2k-1280x800"] {
            assert_eq!(unit_page(no, TextSource::Synthetic), None, "{no:?}");
        }
    }

    /// `ratio_pairs()` holds, of the pairs between two blocks of step a4,
    /// exactly section 7's: Glyph over Line of each kind and unit, on each
    /// renderer that runs the kind, once each: 5 a unit, 20. Pairs with a
    /// block of a later step are left out of the comparison.
    ///
    /// READING: the row is `frame_wall` alone, the one row section 7 names
    /// for a pair on `metal` and `simd` alike, and the one the
    /// concatenation rule reads. (`prepare_wall` could not be taken: it is
    /// near 0 in `retained`.)
    ///
    /// Catches: Line over Glyph; `metal` over `simd` or a kind over a
    /// kind; a unit or `simd` left out; `typing` paired on `simd`, which
    /// no run holds.
    #[test]
    fn the_ratio_pairs_of_the_text_blocks() {
        let ours: BTreeSet<String> = TEXT_UNITS
            .iter()
            .flat_map(|u| {
                let unit = u.name().replace("text:", "text/");
                A4.iter().map(move |(_, n)| format!("{unit}/{n}"))
            })
            .collect();
        let got: Vec<(String, String, Vec<String>)> = ratio_pairs()
            .into_iter()
            .map(|p| (p.num, p.den, p.rows))
            .filter(|(n, d, _)| ours.contains(n) && ours.contains(d))
            .collect();
        let want: BTreeSet<(String, String, Vec<String>)> = ours
            .iter()
            .filter(|n| n.contains("/glyph "))
            .map(|n| {
                (
                    n.clone(),
                    n.replace("/glyph ", "/line "),
                    vec!["frame_wall".to_string()],
                )
            })
            .collect();
        assert_eq!(want.len(), 20);
        assert_eq!(got.len(), want.len(), "a pair missing or twice: {got:?}");
        assert_eq!(got.into_iter().collect::<BTreeSet<_>>(), want);
        // No pair of any step names a `typing` block that no run holds.
        for p in ratio_pairs() {
            for b in [p.num, p.den] {
                assert!(!b.contains(" typing; simd"), "{b}");
            }
        }
    }

    // ------------------------------------------------------ `set_typed`

    /// `set_typed(false)` leaves out the last drawn line's last glyph and
    /// nothing else: at Glyph its instance (the others with the same keys
    /// and fills); at Line the last line's fill is another, of fewer
    /// commands, the other lines' the same. `set_typed(true)` is the page
    /// as laid out, and each state gives the same fill ids again.
    ///
    /// Catches: the first line's or the page's extra lines' last glyph
    /// left out; the glyph drawn whatever the state; one fill id for the
    /// two contents of the last line; a new id on each change.
    #[test]
    fn set_typed_draws_or_leaves_out_the_last_glyph() {
        let mut p = page(&page_config());
        for placement in [GLYPH, Placement::Line] {
            let what = format!("{placement:?}");
            let laid_out = page(&page_config()).scene(placement, 0.0, 1);
            p.set_typed(false);
            let off = p.scene(placement, 0.0, 1);
            p.set_typed(true);
            let on = p.scene(placement, 0.0, 1);
            assert_eq!(on.1, laid_out.1, "{what}: keys");
            assert_eq!(
                on.0.frame.instances.len(),
                laid_out.0.frame.instances.len(),
                "{what}"
            );
            let n = on.0.frame.instances.len();
            if placement == Placement::Line {
                assert_eq!(on.1, off.1, "{what}: one instance a line");
                let (a, b) = (&on.0.frame.instances, &off.0.frame.instances);
                assert_eq!(a[..n - 1], b[..n - 1], "{what}: the other lines");
                assert_ne!(a[n - 1].fill, b[n - 1].fill, "{what}: the last line");
                let commands = |s: &SceneDesc, k: usize| {
                    s.fills[&s.frame.instances[k].fill].path.commands.clone()
                };
                let (full, less) = (commands(&on.0, n - 1), commands(&off.0, n - 1));
                assert!(less.len() < full.len(), "{what}");
                assert_eq!(full[..less.len()], less[..], "{what}: the glyphs before it");
            } else {
                let last_line = p.runs(0.0).0.last().expect("a line").glyphs.len();
                assert!(last_line > 1, "{what}: a last line of one glyph");
                assert_eq!(off.1, on.1[..n - 1], "{what}: keys");
                assert_eq!(
                    off.0.frame.instances,
                    on.0.frame.instances[..n - 1],
                    "{what}"
                );
            }
            for (s, _) in [&on, &off] {
                assert_eq!(
                    s.fills.keys().copied().collect::<BTreeSet<_>>(),
                    s.frame.used_fills(),
                    "{what}: fills no instance names"
                );
            }
            p.set_typed(false);
            assert_eq!(p.scene(placement, 0.0, 1), off, "{what}: off again");
            p.set_typed(true);
            assert_eq!(p.scene(placement, 0.0, 1), on, "{what}: on again");
        }
    }

    /// Whether the last drawn glyph's (glyph, phase) is another instance's
    /// too, on the page of `glyphs` glyphs.
    fn last_glyph_shared(glyphs: usize) -> bool {
        let (scene, _) = page(&config(glyphs)).scene(GLYPH, 0.0, 1);
        let last = scene.frame.instances.last().expect("a glyph").fill;
        scene
            .frame
            .instances
            .iter()
            .filter(|i| i.fill == last)
            .count()
            > 1
    }

    // --------------------------------------------------------- frames

    /// Frames 0 to 5 of every block on `renderer` equal, byte for byte,
    /// `cpu`'s whole frame of section 3's page for that f.
    fn frames_equal_cpu(renderer: TextRenderer) {
        let c = page_config();
        for (b, name) in blocks_on(renderer) {
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            let mut want = Reference::new(&c, &b);
            for f in 0..6 {
                step(&mut w, name);
                let (scene, _) = want.frame(f);
                let cpu = cpu_bytes(&scene, TILE).expect("cpu");
                assert!(cpu.contains(&0), "{name}: a blank reference");
                assert!(w.pixels() == cpu, "{name}: frame {f} differs from cpu's");
            }
        }
    }

    /// [`frames_equal_cpu`] for `simd`'s four blocks.
    ///
    /// Catches: a raster released while a later frame names it; a blank
    /// frame; Line drawn at Glyph's block.
    #[test]
    fn simd_frames_equal_cpu() {
        frames_equal_cpu(TextRenderer::Simd);
    }

    /// `simd`'s four blocks make their workers' trace buffers when the
    /// harness asks, before a frame.
    ///
    /// Catches: `make_trace_buffers` missing from [`TextFrames`].
    #[test]
    fn simd_workers_have_their_trace_buffers_before_a_frame() {
        use crate::workloads::trace_buffers::assert_buffers_when_asked;
        const TEST: &str =
            "workloads::app_text::tests::simd_workers_have_their_trace_buffers_before_a_frame";
        if !crate::trace::tests::alone(TEST) {
            return;
        }
        for (b, name) in blocks_on(TextRenderer::Simd) {
            let mut w = TextFrames::new(b, page(&page_config()), TILE).expect(name);
            assert_buffers_when_asked(&mut w, name);
        }
    }

    /// [`frames_equal_cpu`] for `metal`'s six blocks.
    ///
    /// Catches: also `typing`'s typed glyph on even frames; `typing`
    /// drawn with empty damage or with the damage of the wrong frame pair
    /// (the glyph stays, or never comes).
    #[test]
    fn metal_frames_equal_cpu() {
        if gpu("metal_frames_equal_cpu") {
            frames_equal_cpu(TextRenderer::MetalInPlace);
        }
    }

    /// Every count of frames 0 to 5 of every block on `renderer`, on
    /// `glyphs`' page, against the table's rule worked here: the fills a
    /// frame lacks are made, `full` makes every fill and holds none after
    /// it, `retained` makes none. Frame 0 of `typing` is left out of
    /// `rasters_made` (the design does not say whether its rasters are
    /// made in it or at set-up). Returns `rasters_made` by block.
    fn counts_as_the_table(
        renderer: TextRenderer,
        glyphs: usize,
    ) -> BTreeMap<&'static str, Vec<u64>> {
        let c = config(glyphs);
        let mut out = BTreeMap::new();
        for (b, name) in blocks_on(renderer) {
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            let mut want = Reference::new(&c, &b);
            let mut before = BTreeSet::new();
            for f in 0..6 {
                step(&mut w, name);
                let got = w.counts().expect(name);
                let what = format!("{name}: frame {f}: {got:?}");
                let (scene, _) = want.frame(f);
                let (fills, bytes) = want.fill_bytes(f);
                assert_eq!(got.instances, scene.frame.instances.len() as u64, "{what}");
                assert_eq!(got.fills, fills.len() as u64, "{what}");
                let made = match b.kind {
                    TextKind::Full => fills.len(),
                    TextKind::Retained => 0,
                    TextKind::Typing => fills.difference(&before).count(),
                    _ => unreachable!("a step a5 block"),
                };
                if b.kind != TextKind::Typing || f > 0 {
                    assert_eq!(got.rasters_made, made as u64, "{what}");
                    out.entry(name)
                        .or_insert_with(Vec::new)
                        .push(got.rasters_made);
                }
                let held = if b.kind == TextKind::Full {
                    (0, 0)
                } else {
                    (fills.len() as u64, bytes)
                };
                assert_eq!((got.rasters_held, got.raster_bytes), held, "{what}");
                let metal = renderer == TextRenderer::MetalInPlace;
                assert_eq!(got.candidates.is_some(), metal, "{what}");
                assert_eq!(got.keys_skipped.is_some(), metal, "{what}");
                if metal {
                    // Every tile holds the white page's key at least; an
                    // opaque key of the page has nothing under it to skip.
                    assert!(got.candidates > Some(0), "{what}");
                    assert!(got.keys_skipped < got.candidates, "{what}");
                }
                before = fills;
            }
        }
        out
    }

    /// The Steps row on `simd`: every fill for `full`, 0 for `retained`.
    ///
    /// Catches: `retained` made in its first frame instead of at set-up;
    /// `full` keeping its rasters (nothing made from frame 1 on).
    #[test]
    fn simd_rasters_made() {
        let made = counts_as_the_table(TextRenderer::Simd, SHARED);
        assert_eq!(made.len(), 4);
    }

    /// The Steps row on `metal`: `full` every fill, `retained` 0, Line
    /// `typing` 1 a frame, Glyph `typing` 0 a frame where another instance
    /// of the page holds the typed glyph's (glyph, phase); and on a page
    /// where none does, 1 on odd frames and 0 on even: the table's rule
    /// ("a raster the frame does not use is released").
    ///
    /// READING: "once a glyph and phase is held" is held by an instance of
    /// the frame, not kept from an earlier one.
    ///
    /// Catches: `typing` that rasterizes everything each frame; one that
    /// never releases (Glyph 0 on the second page, Line's rasters held
    /// growing past the frame's); a raster made for Line's old content.
    #[test]
    fn metal_rasters_made() {
        assert!(last_glyph_shared(SHARED) && !last_glyph_shared(UNIQUE));
        if !gpu("metal_rasters_made") {
            return;
        }
        let (glyph, line) = (A4[4].1, A4[5].1);
        let made = counts_as_the_table(TextRenderer::MetalInPlace, SHARED);
        assert_eq!(made.len(), 6);
        assert_eq!(made[glyph], [0; 5], "glyph typing, shared");
        assert_eq!(made[line], [1; 5], "line typing");
        let made = counts_as_the_table(TextRenderer::MetalInPlace, UNIQUE);
        assert_eq!(made[glyph], [1, 0, 1, 0, 1], "glyph typing, unique");
        assert_eq!(made[line], [1; 5], "line typing");
    }

    /// `typing`'s frames from 1 on are rendered with `keyed_damage` of the
    /// frame before and the frame, which is a small part of the page: the
    /// render's own band of tiles lies in the box of the damage grown to
    /// tiles (R43), no pixel outside the grown damage changes from the
    /// frame before (R44), and one inside does. Frame 0's damage, and
    /// every frame's of `full` and `retained`, is the whole surface.
    ///
    /// Catches: `typing` with the whole surface's damage (its frames are
    /// equal all the same); the damage reported and not given to the
    /// render; the damage of the frames f and f + 1.
    #[test]
    fn typing_damages_the_typed_glyph_alone() {
        if !gpu("typing_damages_the_typed_glyph_alone") {
            return;
        }
        let c = page_config();
        let (w_px, whole) = (c.size.width as i32, vec![Rect::of_surface(c.size)]);
        for (b, name) in blocks_on(TextRenderer::MetalInPlace) {
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            let mut want = Reference::new(&c, &b);
            step(&mut w, name);
            assert_eq!(w.damage(), whole, "{name}: frame 0");
            let mut last = want.frame(0);
            let mut pixels = w.pixels();
            for f in 1..5 {
                step(&mut w, name);
                let now = want.frame(f);
                let after = w.pixels();
                if b.kind != TextKind::Typing {
                    assert_eq!(w.damage(), whole, "{name}: frame {f}");
                    continue;
                }
                let damage = keyed_damage(&last.0, &last.1, &now.0, &now.1);
                assert_eq!(w.damage(), damage, "{name}: frame {f}");
                let grown: Vec<Rect> = damage
                    .iter()
                    .map(|r| {
                        Rect::new(
                            r.x0.div_euclid(16) * 16,
                            r.y0.div_euclid(16) * 16,
                            (r.x1 + 15).div_euclid(16) * 16,
                            (r.y1 + 15).div_euclid(16) * 16,
                        )
                    })
                    .collect();
                let area: i32 = grown.iter().map(|r| (r.x1 - r.x0) * (r.y1 - r.y0)).sum();
                assert!(area > 0 && 2 * area < 208 * 120, "{name}: {damage:?}");
                let min = |g: fn(&Rect) -> i32| grown.iter().map(g).min().expect("damage");
                let max = |g: fn(&Rect) -> i32| grown.iter().map(g).max().expect("damage");
                let log = w.metal().expect("a metal block").key_log();
                assert!(!log.passes.is_empty(), "{name}: frame {f}: nothing drawn");
                for p in &log.passes {
                    let t = |v: u32| v as i32 * 16;
                    assert!(
                        t(p.band.tx0) >= min(|r| r.x0)
                            && t(p.band.ty0) >= min(|r| r.y0)
                            && t(p.band.tx1) <= max(|r| r.x1)
                            && t(p.band.ty1) <= max(|r| r.y1),
                        "{name}: frame {f}: rendered tiles {:?} for the damage {damage:?}",
                        p.band
                    );
                }
                let mut changed = 0;
                for (i, (a, b)) in pixels.chunks(4).zip(after.chunks(4)).enumerate() {
                    if a != b {
                        let (x, y) = (i as i32 % w_px, i as i32 / w_px);
                        assert!(
                            grown
                                .iter()
                                .any(|r| r.x0 <= x && x < r.x1 && r.y0 <= y && y < r.y1),
                            "{name}: frame {f}: ({x}, {y}) changed outside {damage:?}"
                        );
                        changed += 1;
                    }
                }
                assert!(changed > 0, "{name}: frame {f} shows no change");
                (last, pixels) = (now, after);
            }
        }
    }

    // ----------------------------------------------------------- rows

    /// The rows every block has.
    const ROWS: [&str; 4] = ["frame_wall", "frame_cpu", "build_wall", "prepare_wall"];
    /// A `metal` block's further rows.
    const METAL_ROWS: [&str; 2] = ["gpu_flush", "gpu_frame"];

    /// `out`'s rows by name, checked against section 3's list for
    /// `renderer`: each once and no other, finite and not negative, the
    /// two spans inside the frame's; on `metal`, `gpu_frame` less
    /// `gpu_flush` the render's GPU time.
    fn rows_of(out: &FrameOut, renderer: TextRenderer, what: &str) -> BTreeMap<String, f64> {
        let rows: BTreeMap<String, f64> = out.rows.iter().cloned().collect();
        assert_eq!(rows.len(), out.rows.len(), "{what}: a row twice");
        let mut want: BTreeSet<&str> = ROWS.into();
        if renderer == TextRenderer::MetalInPlace {
            want.extend(METAL_ROWS);
        }
        let got: BTreeSet<&str> = rows.keys().map(String::as_str).collect();
        assert_eq!(got, want, "{what}");
        for (k, v) in &rows {
            assert!(v.is_finite() && *v >= 0.0, "{what}: {k} {v}");
        }
        assert!(rows["build_wall"] > 0.0, "{what}: {rows:?}");
        assert!(
            rows["build_wall"] + rows["prepare_wall"] <= rows["frame_wall"] + 1e-3,
            "{what}: {rows:?}"
        );
        match (renderer, out.gpu) {
            (TextRenderer::Metal, _) => unreachable!("a step a5 block"),
            (TextRenderer::Simd, gpu) => assert_eq!(gpu, None, "{what}"),
            (TextRenderer::MetalInPlace, None) => panic!("{what}: no GPU span"),
            (TextRenderer::MetalInPlace, Some((start, end))) => {
                let render = (end - start) * 1e6;
                assert!(render > 0.0, "{what}");
                let sum = render + rows["gpu_flush"];
                assert!(
                    (rows["gpu_frame"] - sum).abs() <= 1e-3 * sum,
                    "{what}: gpu_frame of {rows:?} is not the render's {render} and gpu_flush"
                );
            }
        }
        rows
    }

    /// Frames 0 to 3 of every block on `renderer`: [`rows_of`], `full`
    /// spending time in `prepare_wall`, `retained` less there than in
    /// `build_wall`.
    fn rows_of_every_kind(renderer: TextRenderer) {
        let c = page_config();
        for (b, name) in blocks_on(renderer) {
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            for f in 0..4 {
                let what = format!("{name}: frame {f}");
                let rows = rows_of(&step(&mut w, name), renderer, &what);
                match b.kind {
                    TextKind::Full => assert!(rows["prepare_wall"] > 0.0, "{what}"),
                    TextKind::Retained => {
                        assert!(
                            rows["prepare_wall"] < rows["build_wall"],
                            "{what}: {rows:?}"
                        );
                    }
                    TextKind::Typing => {}
                    _ => unreachable!("a step a5 block"),
                }
            }
        }
    }

    /// [`rows_of_every_kind`] on `simd`.
    ///
    /// READING: the rows are exactly section 3's; a `simd` block has no
    /// GPU row, not one of 0.
    ///
    /// Catches: `build_wall` and `prepare_wall` swapped; a row missing.
    #[test]
    fn simd_rows() {
        rows_of_every_kind(TextRenderer::Simd);
    }

    /// [`rows_of_every_kind`] on `metal`; then `full` with the tail floor
    /// at one piece (design/019's T2), so that each frame's batch is
    /// flushed early: `gpu_flush` is above 0 and in `gpu_frame`.
    ///
    /// READING: no `gpu_cb_plain` row (section 1: "never `gpu_cb_plain`
    /// alone", and section 3 lists none).
    ///
    /// Catches: `gpu_frame` as `gpu_cb_plain`, without the early chains;
    /// `gpu_flush` written as 0; early flushes turned off for the block
    /// (`set_early(false)`, as the `flat-frame` groups do); no probe set
    /// (no flush times).
    #[test]
    fn metal_rows() {
        if !gpu("metal_rows") {
            return;
        }
        rows_of_every_kind(TextRenderer::MetalInPlace);
        for (b, name) in [A4[0], A4[1]] {
            let mut w = TextFrames::new(b, page(&page_config()), TILE).expect(name);
            w.metal().expect("a metal block").set_tail_floor(1);
            for f in 0..3 {
                let what = format!("{name}: frame {f}, flushed early");
                let rows = rows_of(&step(&mut w, name), TextRenderer::MetalInPlace, &what);
                assert!(rows["gpu_flush"] > 0.0, "{what}: {rows:?}");
            }
        }
    }

    // ----------------------------------------------- no layout, the check

    /// A temporary directory of the system's, removed when dropped (a run
    /// writes a `names.local.tsv` in it, never read here).
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let p = std::env::temp_dir().join(format!(
                "spinext-timing-text-test-{}-{tag}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).expect("a temporary directory");
            TempDir(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// No frame lays out: a page is laid out from a copy of Noto Sans, the
    /// copy is deleted, and every kind's frames still draw (a layout reads
    /// the font file). That `TextFrames` takes a laid-out `TextPage`, whose
    /// config is private, keeps a frame from a layout by its types; this
    /// pins that none gets round it. What it cannot pin: that `build_wall`
    /// covers no more than `scene` and `to_frame`.
    ///
    /// Catches: `TextPage::new` in `setup` or `frame`.
    #[test]
    fn no_frame_lays_out() {
        let test = "no_frame_lays_out";
        let Some(font) = noto_sans() else {
            assert!(!corpus_required(), "{test}: {REQUIRE_CORPUS_VAR} is set");
            println!("SKIPPED: {test}: the corpus has no Noto Sans");
            return;
        };
        let metal = gpu(test);
        for (b, name) in A4 {
            if b.renderer == TextRenderer::MetalInPlace && !metal {
                continue;
            }
            let dir = TempDir::new("font");
            let copy = dir.0.join("font.ttf");
            std::fs::copy(&font, &copy).expect("a copy of the font");
            let c = PageConfig {
                text: TextSource::Font(copy),
                ..page_config()
            };
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            drop(dir);
            assert!(TextPage::new(c).is_err(), "a layout without its font");
            for _ in 0..3 {
                step(&mut w, name);
            }
        }
    }

    /// The items section 3 names, in no order.
    const ITEMS: [&str; 5] = [
        "instances",
        "fills",
        "rasters_held",
        "raster_bytes",
        "rasters_made",
    ];
    /// A `metal` block's further items.
    const METAL_ITEMS: [&str; 2] = ["candidates", "keys_skipped"];

    /// `items` (a block's own, before the host's) against section 3's
    /// list: `pixels`, then the counts of the check's frames 2 and 3.
    fn assert_items(b: &TextBlock, items: &BTreeMap<String, String>, what: &str) {
        let c = page_config();
        let mut want = Reference::new(&c, b);
        let get = |k: &str| {
            items
                .get(k)
                .unwrap_or_else(|| panic!("{what}: no item {k}"))
        };
        assert!(!get("pixels").is_empty(), "{what}");
        let frames: Vec<(SceneDesc, (BTreeSet<FillId>, u64))> = (2..4)
            .map(|f| (want.frame(f).0, want.fill_bytes(f)))
            .collect();
        let pair = |g: &dyn Fn(usize) -> u64| format!("{},{}", g(0), g(1));
        let fills = |i: usize| frames[i].1.0.len() as u64;
        let (full, typing) = (b.kind == TextKind::Full, b.kind == TextKind::Typing);
        assert_eq!(
            get("instances"),
            &pair(&|i| frames[i].0.frame.instances.len() as u64),
            "{what}"
        );
        assert_eq!(get("fills"), &pair(&fills), "{what}");
        assert_eq!(
            get("rasters_held"),
            &pair(&|i| if full { 0 } else { fills(i) }),
            "{what}"
        );
        assert_eq!(
            get("raster_bytes"),
            &pair(&|i| if full { 0 } else { frames[i].1.1 }),
            "{what}"
        );
        let made = match (full, typing && b.placement == Placement::Line) {
            (true, _) => pair(&fills),
            (_, true) => "1,1".to_string(),
            _ => "0,0".to_string(),
        };
        assert_eq!(get("rasters_made"), &made, "{what}");
        for k in METAL_ITEMS {
            if b.renderer == TextRenderer::MetalInPlace {
                let v: Vec<u64> = get(k)
                    .split(',')
                    .map(|v| v.parse().unwrap_or_else(|_| panic!("{what}: {k} {v:?}")))
                    .collect();
                assert_eq!(v.len(), 2, "{what}: {k}");
                assert!(k != "candidates" || v.iter().all(|&n| n > 0), "{what}");
            } else {
                assert!(!items.contains_key(k), "{what}: {k} on simd");
            }
        }
    }

    /// [`text_checked`] on the small page, every block: its items are
    /// section 3's ([`assert_items`]) and `pixels`, and the frames go on
    /// from frame 4, with the check's rasters held.
    ///
    /// READING: each count is the check's frames 2 and 3 joined by a
    /// comma, as `bench`'s items are its two steady frames'; the timed
    /// frames go on from the check's.
    ///
    /// Catches: `rasters_made` read from frame 0; an item of one frame
    /// only (`typing`'s two differ); the frames after the check begun
    /// again at 0 with other rasters.
    #[test]
    fn the_check_gives_the_items() {
        let metal = gpu("the_check_gives_the_items");
        for (b, name) in A4 {
            if b.renderer == TextRenderer::MetalInPlace && !metal {
                continue;
            }
            let c = page_config();
            let (mut w, items) = text_checked(b, name, &c, TILE).expect(name);
            let n = items.len();
            let items: BTreeMap<String, String> = items.into_iter().collect();
            assert_eq!(items.len(), n, "{name}: an item twice");
            assert_items(&b, &items, name);
            let known: BTreeSet<&str> = ITEMS.into_iter().chain(METAL_ITEMS).collect();
            for k in items.keys() {
                assert!(
                    known.contains(k.as_str()) || k == "pixels" || k == "note",
                    "{name}: an item {k} the design does not name"
                );
            }
            let mut want = Reference::new(&c, &b);
            for f in 4..6 {
                step(&mut w, name);
                let cpu = cpu_bytes(&want.frame(f).0, TILE).expect("cpu");
                assert!(w.pixels() == cpu, "{name}: frame {f} after the check");
            }
        }
    }

    // ---------------------------------------------------------- a run

    fn open(p: PathBuf) -> std::io::BufReader<std::fs::File> {
        std::io::BufReader::new(std::fs::File::open(p).expect("a run's file"))
    }

    /// The block names of `list` in the order first seen, less the ones
    /// before.
    fn order(list: impl Iterator<Item = String>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for b in list {
            if !out.contains(&b) {
                out.push(b);
            }
        }
        out
    }

    /// Two runs of the harness into one directory (rotations 0 and 1), one
    /// sample a block, of the test unit ([`UNIT`], three blocks) and of an
    /// existing group's unit, `damage:glyph` (two blocks): the names, rows
    /// and items that reach the files; the `text` unit's blocks as listed
    /// in the first run and reversed in the second; `damage:glyph`'s in
    /// one order in both, though the units themselves rotate.
    ///
    /// READING: a run in this process (`run::execute`, what the binary's
    /// `run` calls) of a unit that exists only under test: the smallest
    /// real unit has 20 blocks at a5, each warmed for at least 0.5 s.
    ///
    /// Catches: the unit's blocks in the listed order whatever the
    /// rotation, reversed always, or rotated; `rotation` not given to the
    /// units; `ordered_blocks` applied in the host, to every group; a row
    /// or item lost between the block and the files.
    #[test]
    #[ignore = "about 10 s: run by name in the checks of a4 to a9"]
    fn runs_write_the_blocks_and_reverse_them_on_odd_rotations() {
        if !gpu("runs_write_the_blocks_and_reverse_them_on_odd_rotations") {
            return;
        }
        let dir = TempDir::new("run");
        let args = RunArgs {
            out: dir.0.clone(),
            profile: Profile::V1,
            units: vec![Unit::Text(UNIT), Unit::Damage("glyph")],
            params: Params {
                b2b_samples: 1,
                ..Params::default()
            },
        };
        let mut summaries = Vec::new();
        for run in 1..=2 {
            assert_eq!(execute(&args).expect("a run").run, run);
            let s = SummaryFile::read(open(dir.0.join("summary.tsv"))).expect("summary.tsv");
            summaries.push(s);
        }
        let ours = |b: &String| b.starts_with("text/");
        let names: Vec<String> = LISTED
            .iter()
            .map(|l| {
                let (_, n) = A4.iter().find(|(b, _)| b == l).expect("a listed block");
                format!("text/{UNIT}/{n}")
            })
            .collect();

        // `summary.tsv` after the first run: one run, rotation 0.
        let first = order(summaries[0].rows.iter().map(|r| r.block.clone()));
        let (text, damage): (Vec<String>, Vec<String>) = first.into_iter().partition(ours);
        assert_eq!(text, names, "rotation 0");
        assert_eq!(damage.len(), 2, "{damage:?}");
        // The second run's own order, from its samples (`summary.tsv` then
        // covers both runs, in the order first seen).
        let samples = SamplesFile::read(open(dir.0.join("samples.tsv"))).expect("samples.tsv");
        let of_run = |n: u32| {
            order(
                samples
                    .samples
                    .iter()
                    .filter(|s| s.run == n)
                    .map(|s| s.block.clone()),
            )
        };
        let second = of_run(2);
        assert!(second[0].starts_with("render/"), "the units rotate");
        let (text, again): (Vec<String>, Vec<String>) = second.into_iter().partition(ours);
        let reversed: Vec<String> = names.iter().rev().cloned().collect();
        assert_eq!(text, reversed, "rotation 1");
        assert_eq!(again, damage, "damage:glyph's order at rotation 1");

        // Each block's rows, probes aside, and its items, in both runs.
        let runs = RunsFile::read(open(dir.0.join("runs.tsv"))).expect("runs.tsv");
        for (b, name) in LISTED.iter().zip(&names) {
            let mut want: BTreeSet<String> = ROWS.map(String::from).into();
            if b.renderer == TextRenderer::MetalInPlace {
                want.extend(METAL_ROWS.map(String::from));
            }
            for run in &runs.runs {
                let got: BTreeSet<String> = samples
                    .samples
                    .iter()
                    .filter(|s| s.run == run.run && s.block == *name)
                    .filter(|s| !s.row.starts_with("probe_"))
                    .map(|s| s.row.clone())
                    .collect();
                assert_eq!(got, want, "{name}: run {}", run.run);
                let prefix = format!("{name}::");
                let items: BTreeMap<String, String> = run
                    .items
                    .iter()
                    .filter_map(|(k, v)| Some((k.strip_prefix(&prefix)?.to_string(), v.clone())))
                    .collect();
                assert_items(b, &items, name);
                assert_eq!(items["frames"], "1", "{name}");
            }
        }
    }
}
