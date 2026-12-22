// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `text` blocks (design/020 section 3, step a4: the kinds `full`,
//! `retained` and `typing`): a page of body text ([`TextPage`]) drawn at
//! Glyph and at Line, on `metal` in place and on `simd`, back to back,
//! offscreen. A unit ([`super::TEXT_UNITS`]) carries its page and its
//! surface size ([`unit_page`]); `--size` does not apply.
//!
//! Frame f of a kind, f counting from 0 at the block's first check frame:
//!
//! | Kind | Frame f | Rasters |
//! |---|---|---|
//! | `full` | scroll 0 | every fill prepared, rasterized, released after the frame |
//! | `retained` | scroll 0 | made at set-up |
//! | `typing` | `set_typed(f odd)`; damage `keyed_damage` of the frames f − 1 and f | a fill frame f − 1 lacked is prepared and rasterized; a raster frame f does not use is released |
//!
//! Frame 0 of every kind, and every frame of `full` and `retained`,
//! damages the whole surface. `metal` runs all three kinds, `simd` `full`
//! and `retained`.
//!
//! **The timed span** holds no layout: a [`TextFrames`] is made from a
//! page already laid out. Rows, microseconds: `frame_wall`; `frame_cpu`
//! (the measuring thread's); `build_wall`, the instance list assembled
//! from the laid-out lines and the held rasters (`TextPage::scene`,
//! `SceneDesc::to_frame`); `prepare_wall`, the new fills prepared; on
//! `metal` also `gpu_flush` (the GPU time of the frame's flushes in
//! command buffers of their own, design/019 section 8) and `gpu_frame`
//! (the render's command buffer and `gpu_flush`). Early flushes stay at
//! the renderer's default.
//!
//! **Before timing** ([`text_checked`]), frame 0 must equal `cpu`'s byte
//! for byte and frames 1 to 3 `simd`'s; the timed frames, warm-up
//! included, go on from frame 4. Items: `pixels`, then [`TextCounts`]'
//! fields by their names over the frames 2 and 3, joined by a comma.

use spinext_core::{Rect, TileSize};
use spinext_metal::renderer::MetalRenderer;
use spinext_testkit::multiapp::{TextSource, noto_sans};
use spinext_testkit::textpage::{PageConfig, Placement, TextPage};

use super::host::{FrameOut, Frames, Host};

/// A frame kind of the `text` blocks. Step a5 adds `scroll`, `scroll-kept`
/// and `scroll-blit` here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    /// Scroll 0, every fill prepared, rasterized and released each frame.
    Full,
    /// Scroll 0, the rasters made at set-up.
    Retained,
    /// The last drawn line's last glyph drawn on odd frames only.
    Typing,
}

/// What draws a `text` block, as its name gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRenderer {
    /// `metal in place`.
    MetalInPlace,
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

impl TextBlock {
    /// The block's name in the unit `unit` (`2k-1280x800`, ...):
    /// `text/{unit}/{glyph|line} {kind}; {metal in place|simd}; b2b warm`.
    pub fn name(&self, unit: &str) -> String {
        let _ = unit;
        todo!("design/020 step a4: a text block's name")
    }
}

/// The blocks of a `text` unit in the listed order (design/020 section 7;
/// a run with an odd rotation reverses it).
///
/// READING: the order is `metal`'s blocks, then `simd`'s, each by kind in
/// section 3's order, Glyph before Line; the design fixes which blocks,
/// not their order. Step a5's kinds follow `typing` within a renderer.
pub fn text_blocks() -> Vec<TextBlock> {
    todo!("design/020 step a4: a text unit's blocks")
}

/// The page of the unit `unit`, its glyphs from `text`; `None` for a name
/// that is no `text` unit's.
pub fn unit_page(unit: &str, text: TextSource) -> Option<PageConfig> {
    let _ = (unit, text);
    todo!("design/020 step a4: a text unit's page")
}

/// A block's renderer, page, rasters and frame number.
///
/// It is made from a page already laid out, and holds no [`PageConfig`],
/// so that no frame can lay out.
pub struct TextFrames {
    _page: TextPage,
}

impl TextFrames {
    /// `block`'s frames of `page` at tile size `tile`, frame 0 next: the
    /// renderer made, `retained`'s rasters made, nothing drawn.
    pub fn new(block: TextBlock, page: TextPage, tile: TileSize) -> Result<TextFrames, String> {
        let _ = (block, page, tile);
        todo!("design/020 step a4: a text block's set-up")
    }

    /// The last frame's pixels, `Target::as_bytes`' layout.
    pub fn pixels(&self) -> Vec<u8> {
        todo!("design/020 step a4: the last frame's pixels")
    }

    /// The damage the last frame was rendered with.
    pub fn damage(&self) -> &[Rect] {
        todo!("design/020 step a4: the last frame's damage")
    }

    /// The last frame's counts.
    pub fn counts(&mut self) -> Result<TextCounts, String> {
        todo!("design/020 step a4: the last frame's counts")
    }

    /// The renderer of a `metal` block.
    pub fn metal(&mut self) -> Option<&mut MetalRenderer> {
        todo!("design/020 step a4: a metal block's renderer")
    }
}

/// `setup`: work before a frame that is no part of it. `frame`: frame f
/// as the module says, timed, f one more each time.
impl Frames for TextFrames {
    fn setup(&mut self) -> Result<(), String> {
        todo!("design/020 step a4: before a text frame")
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        todo!("design/020 step a4: a text frame")
    }
}

/// `block` (named `name` in errors) on the page `config` after its check:
/// frame 0 equal to `cpu`'s, frames 1 to 3 to `simd`'s, byte for byte;
/// its frames, frame 4 next, and its items. An error when a frame
/// differs.
pub fn text_checked(
    block: TextBlock,
    name: &str,
    config: &PageConfig,
    tile: TileSize,
) -> Result<(TextFrames, Vec<(String, String)>), String> {
    let _ = (block, name, config, tile);
    todo!("design/020 step a4: a text block's check and items")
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
    let _ = (h, unit, config, listed);
    todo!("design/020 step a4: a text unit's blocks run")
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
    fn simd_frames_equal_cpu() {
        frames_equal_cpu(TextRenderer::Simd);
    }

    /// [`frames_equal_cpu`] for `metal`'s six blocks.
    ///
    /// Catches: also `typing`'s typed glyph on even frames; `typing`
    /// drawn with empty damage or with the damage of the wrong frame pair
    /// (the glyph stays, or never comes).
    #[test]
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
    #[ignore = "a4"]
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
