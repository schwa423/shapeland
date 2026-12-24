// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `cards` blocks, macOS and the feature `app-blocks` only: the demo's
//! cards with soft shadows and a blurred panel ([`crate::cards`]), `metal`
//! rendering in place, offscreen, shadows and blur by the GPU's passes. A
//! unit ([`super::CARDS_UNITS`]) carries its surface size; `--size` does not
//! apply.
//!
//! In every block one card, the message, goes by whole pixels each frame and
//! its shadow with it; every other card stands as in the scene's frame 0.
//! The kinds ([`Kind`]) differ in the panel, so that each adds one thing to
//! the one before, in blocks
//! `cards/{WxH}/{kind}; metal in place; {b2b warm|paced 16.7 ms}`:
//!
//! | Kind | Panel | A frame's effects make |
//! |---|---|---|
//! | `card moved` | not shown | nothing: shadows drawn from kept images |
//! | `blur kept` | at rest | nothing: the panel drawn from its kept image |
//! | `blur made` | its shapes' colours change | the blur's input and output, once each |
//!
//! With `--bench-markers` a kind has a third block, `...; b2b warm;
//! sampled`, whose renderer samples its stages; the others never do.
//!
//! READING: a frosted panel, which blurs what is behind it, has no block:
//! the effects crate has no such effect. Its kind's place is the end of
//! [`Kind::ALL`].
//!
//! A kind has [`STEPS`] + 1 distinct frames, the scene's from [`FIRST`] on,
//! drawn forth and back ([`tri`]), so that each differs from the one before
//! and every one can be checked. The damage is the whole surface, as the
//! `game` blocks' is.
//!
//! **The timed part** of a frame: the player places the cards, makes the
//! rasters and the effects' images that it lacks and composes the frame;
//! the frame is rendered in place and waited for, and what it does not use
//! is released. **Not timed**, named by the item `untimed`: the description
//! of the panel shown. The times of the effects' command buffers are
//! recorded in every block and read after the timed part.
//!
//! Rows, microseconds: those of the `game` blocks (`frame_wall`,
//! `frame_cpu`, `prepare_wall`, `gpu_flush`, `gpu_frame`) and, before
//! `gpu_frame`, `gpu_fragments`, the renders of a blur's input, and
//! `gpu_effects`, the effects' command buffers: halvings, blurs, shadows
//! and copies. `gpu_frame` is the sum of the flushes, the effects, the
//! fragments and the frame's own render. In a `sampled` block then the
//! stage set's, of the frame's own render.
//!
//! **Before timing** each of the kind's frames must equal `cpu`'s, its
//! effects by the CPU's passes, within [`OFF`] level of 255 a channel, the
//! bound of the effects' own tests: the two compute a blur and a shadow in
//! different arithmetic. Items: `pixels`, `untimed`; the counts [`NAMES`]
//! of those frames, joined by a comma; the host's; then, over all the
//! frames after the check, warm-up included, `run_frames` and what their
//! effects made ([`made_in`]). That a blur was kept, or made again in every
//! frame, is checked there as in the pixel check: a block of which it is
//! not true is an error.

use std::time::Instant;

use objc2::Message;
use spinext_core::{Color, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_effects::{CpuPasses, MetalPasses, PassLog, Passes};
use spinext_metal::renderer::testing::Hooks;
use spinext_metal::renderer::{InPlace, MetalRenderer};

use super::app_text::tri;
use super::host::{FrameOut, Frames, Host};
use super::ordered_blocks;
use super::stages::{metal, pixels_item};
use super::windows::{Gpu, STEPS, Timing, count_items, timings};
use crate::cards::panel::Panel;
use crate::cards::play::Player;
use crate::cards::{Cards, Motion};
use crate::profile;

/// The scene's frame that is a block's frame 0: from there on the message
/// goes by at least a pixel at each step, most of it on the surface.
const FIRST: u64 = 120;

/// How far a channel may be from `cpu`'s, levels of 255.
const OFF: u8 = 1;

/// The surface of the unit `unit` (`1920x1080`, ...), a name of
/// [`super::CARDS_UNITS`] after `cards:`.
pub(super) fn cards_size(unit: &str) -> Option<SurfaceSize> {
    match unit {
        "1920x1080" => Some(SurfaceSize::new(1920, 1080)),
        "3840x2160" => Some(SurfaceSize::new(3840, 2160)),
        _ => None,
    }
}

/// What a frame does beside moving a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Nothing: the panel is not shown.
    Moved,
    /// It draws the panel from its kept image.
    Kept,
    /// It makes the panel's blur again.
    Made,
}

impl Kind {
    /// The kinds in the listed order.
    pub const ALL: [Kind; 3] = [Kind::Moved, Kind::Kept, Kind::Made];

    /// What a block's name says of it.
    fn name(self) -> &'static str {
        match self {
            Kind::Moved => "card moved",
            Kind::Kept => "blur kept",
            Kind::Made => "blur made",
        }
    }

    /// The panel in the distinct frame `k`, `rest` being the scene's at
    /// rest. A changed colour changes the blur's input and no raster.
    fn shown(self, rest: &Panel, k: u64) -> Panel {
        let mut panel = rest.clone();
        match self {
            Kind::Moved => panel.opacity = 0,
            Kind::Kept => {}
            Kind::Made => {
                for shape in &mut panel.shapes {
                    let [r, g, b, a] = shape.color.to_bytes();
                    let less = |c: u8| c.saturating_sub(4 * k as u8);
                    shape.color = Color::from_bytes([less(r), less(g), less(b), a]);
                }
            }
        }
        panel
    }
}

/// The name of the block of `kind` in the unit `unit`.
pub(super) fn cards_name(unit: &str, kind: Kind, timing: Timing) -> String {
    format!("cards/{unit}/{}; {}", kind.name(), timing.name())
}

/// The scene of every block on `size`.
fn scene(size: SurfaceSize) -> Cards {
    Cards::new(size).only(Motion::Slide)
}

/// `cpu`'s pixels of the distinct frames of `kind` on `size`.
fn references(kind: Kind, size: SurfaceSize, tile: TileSize) -> Result<Vec<Vec<u8>>, String> {
    let (mut cpu, mut passes) = (CpuRenderer::new(), CpuPasses::new());
    let cards = scene(size);
    let rest = cards.panel(0);
    let mut player = Player::with_panel_of(&mut passes.on(&mut cpu), cards)?;
    let mut all: Vec<Vec<u8>> = Vec::new();
    for k in 0..=STEPS {
        player.redraw();
        let shown = kind.shown(&rest, k);
        let frame = player.build_with(&mut passes.on(&mut cpu), FIRST + k, &shown, [0, 0])?;
        let mut target = Target::new(size);
        cpu.render(frame, tile, &mut target)
            .map_err(|e| format!("cpu: {e:?}"))?;
        player.release(&mut cpu)?;
        let bytes = target.into_bytes();
        if all.last() == Some(&bytes) {
            return Err(format!("{}: a step that changes nothing", kind.name()));
        }
        all.push(bytes);
    }
    Ok(all)
}

/// The pixels in which `got` differs from `cpu`'s `want`, and the largest
/// difference of a channel; an error if that is above [`OFF`].
fn near(got: &[u8], want: &[u8]) -> Result<(u64, u8), String> {
    if got.len() != want.len() {
        return Err(format!("{} bytes, cpu's {}", got.len(), want.len()));
    }
    let (mut pixels, mut most, mut far) = (0, 0, 0u64);
    for (a, b) in got.chunks_exact(4).zip(want.chunks_exact(4)) {
        if a != b {
            let off = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
            let off = off.unwrap_or(0);
            pixels += 1;
            most = most.max(off);
            far += u64::from(off > OFF);
        }
    }
    if far > 0 {
        return Err(format!(
            "{far} pixels differ from cpu's by more than {OFF} level of 255, at most by {most}"
        ));
    }
    Ok((pixels, most))
}

/// The items of what the effects of `frames` frames of `kind` made, by the
/// passes' log of those frames; an error if a kept image was made again, or
/// in `blur made` one was not made in some frame.
fn made_in(kind: Kind, frames: u64, log: &PassLog) -> Result<Vec<(String, String)>, String> {
    // A blur is two passes, one each way.
    let blurs = log.blurs / 2;
    let want = if kind == Kind::Made { frames } else { 0 };
    let made = [
        ("blurs_made", blurs, want),
        ("blur_inputs_rendered", log.fragment_renders, want),
        ("shadow_passes", log.shadow_passes, 0),
    ];
    for (name, made, want) in made {
        if made != want {
            return Err(format!("{name} {made} in {frames} frames, not {want}"));
        }
    }
    let mut items = vec![("run_frames".to_string(), frames.to_string())];
    items.extend(made.map(|(name, made, _)| (format!("run_{name}"), made.to_string())));
    items.push(("run_copies".to_string(), log.copies.to_string()));
    Ok(items)
}

/// A block's renderer, passes, scene and frame number.
struct CardsFrames {
    r: MetalRenderer,
    passes: MetalPasses,
    player: Player,
    kind: Kind,
    /// The panel at rest, and as the next frame shows it.
    rest: Panel,
    shown: Panel,
    tile: TileSize,
    sampled: bool,
    /// The next frame's number.
    next: u64,
    /// The last frame's render, dropped before the next.
    last: Option<InPlace>,
}

impl CardsFrames {
    /// The state before frame 0 of `kind` on a surface of `size`.
    fn new(kind: Kind, size: SurfaceSize, tile: TileSize, sampled: bool) -> Result<Self, String> {
        let mut r = metal("cards")?;
        r.set_probe(sampled)?;
        let mut passes = MetalPasses::new(&mut r)?;
        passes.set_timed(true);
        let cards = scene(size);
        let rest = cards.panel(0);
        let player = Player::with_panel_of(&mut passes.on(&mut r), cards)?;
        Ok(CardsFrames {
            r,
            passes,
            player,
            kind,
            shown: rest.clone(),
            rest,
            tile,
            sampled,
            next: 0,
            last: None,
        })
    }

    /// The step of the wave that the next frame is.
    fn step(&self) -> u64 {
        tri(self.next, STEPS)
    }

    /// What the effects did since the block's start.
    fn log(&mut self) -> PassLog {
        self.passes.on(&mut self.r).log()
    }
}

/// `setup`: the last frame's token and what was recorded since it dropped,
/// and the panel shown next, untimed. `frame`: the next frame, timed.
impl Frames for CardsFrames {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        self.r.take_render_times();
        self.r.take_flush_times();
        self.passes.take_times()?;
        self.shown = self.kind.shown(&self.rest, self.step());
        self.player.redraw();
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let f = FIRST + self.step();
        self.next += 1;
        let c0 = profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let on = &mut self.passes.on(&mut self.r);
        let frame = self.player.build_with(on, f, &self.shown, [0, 0])?;
        let prepare = t0.elapsed().as_secs_f64() * 1e6;
        let token = self
            .r
            .render_in_place(frame, self.tile, &frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        token.wait();
        self.player.release(&mut self.r)?;
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(token);

        let gpu = Gpu::take(&mut self.r, self.sampled)?;
        let passes = self.passes.take_times()?;
        let effects = passes.iter().fold(0.0, |s, p| s + p.gpu_seconds * 1e6);
        let mut rows: Vec<(String, f64)> = [
            ("frame_wall", wall),
            ("frame_cpu", c1.saturating_sub(c0) as f64 / 1e3),
            ("prepare_wall", prepare),
            ("gpu_flush", gpu.flush),
            ("gpu_fragments", gpu.fragments),
            ("gpu_effects", effects),
            ("gpu_frame", gpu.renders + gpu.flush + effects),
        ]
        .map(|(k, v)| (k.to_string(), v))
        .into();
        rows.extend(gpu.stages);
        Ok(FrameOut {
            rows,
            gpu: gpu.span,
            traced: None,
        })
    }
}

/// The counts of a checked frame: its instances, cards and shadows; what
/// was made for it, of the shadows' images, the cards' rasters and the blur
/// (`blur_inputs_rendered`: renders of what the blur is of), with the
/// passes; the bytes held after it, of the shadows' images, of the blur's
/// two images and of its scratch; the renderer's key candidates and keys
/// left out under opaque ones; the pixels that differ from `cpu`'s.
const NAMES: [&str; 17] = [
    "instances",
    "cards",
    "shadows",
    "shadow_images_made",
    "shadow_passes",
    "card_rasters_made",
    "blurs_made",
    "blur_inputs_rendered",
    "blur_input_tiles",
    "blur_halvings",
    "copies",
    "shadow_bytes",
    "blur_bytes",
    "blur_scratch_bytes",
    "candidates",
    "keys_skipped",
    "cpu_diff_px",
];

/// The frames of `kind` on `size` after their check (`name` in errors)
/// against `want`, `cpu`'s pixels of each, and the block's items.
fn checked(
    name: &str,
    (kind, size): (Kind, SurfaceSize),
    want: &[Vec<u8>],
    tile: TileSize,
    sampled: bool,
) -> Result<(CardsFrames, Vec<(String, String)>), String> {
    let fail = |e: String| format!("{name}: {e}");
    let mut w = CardsFrames::new(kind, size, tile, sampled).map_err(fail)?;
    let mut counts: Vec<[u64; NAMES.len()]> = Vec::new();
    let mut most = 0;
    for (f, want) in want.iter().enumerate() {
        let fail = |e: String| format!("{name}: frame {f}: {e}");
        let start = w.log();
        w.setup().map_err(fail)?;
        w.frame().map_err(fail)?;
        let log = w.log().since(&start);
        let got = w.last.as_ref().map(InPlace::pixels).unwrap_or_default();
        let (diff, off) = near(&got, want).map_err(fail)?;
        most = most.max(off);
        let c = w.player.counts();
        let blur_bytes = w.player.blurs().map_or(0, |b| b.bytes());
        if (blur_bytes > 0) != (kind != Kind::Moved) {
            // Without its effect the panel would be drawn as it is.
            return Err(fail(format!("a blur of {blur_bytes} bytes")));
        }
        if f > 0 {
            // Frame 0 makes everything.
            made_in(kind, 1, &log).map_err(fail)?;
        }
        counts.push([
            w.player.frame().instances.len() as u64,
            c.cards,
            c.shadows,
            c.images_made,
            log.shadow_passes,
            c.rasters_made,
            log.blurs / 2,
            log.fragment_renders,
            log.fragment_tiles,
            log.halvings,
            log.copies,
            c.image_bytes,
            blur_bytes,
            log.scratch_bytes,
            w.r.key_log().candidates,
            w.r.keys_skipped(),
            diff,
        ]);
    }
    let mut items = pixels_item(&format!(
        "every distinct frame, 0 to {}, within {OFF} level of 255 of cpu's, at most {most} off",
        want.len() - 1
    ));
    items.push((
        "untimed".to_string(),
        "the description of the panel shown, made before each frame".to_string(),
    ));
    items.extend(count_items(NAMES, &counts));
    Ok((w, items))
}

/// The unit `cards:{unit}` on a surface of `size`: its kinds, and the
/// blocks of each, in the order [`ordered_blocks`] gives for the run's
/// rotation, each block after its check; then the block's `run_` items.
fn run(h: &mut Host<'_>, unit: &str, size: SurfaceSize) -> Result<(), String> {
    let (tile, rotation) = (h.tile(), h.params.rotation);
    for kind in ordered_blocks(Kind::ALL.into(), rotation) {
        let want = references(kind, size, tile)?;
        for timing in ordered_blocks(timings(h.params.bench_markers), rotation) {
            let name = cards_name(unit, kind, timing);
            let (mut w, items) = checked(&name, (kind, size), &want, tile, timing.sampled)?;
            let (start, first) = (w.log(), w.next);
            let (pace, samples) = timing.pace.plan(&h.params);
            let device = w.r.device().retain();
            h.block(name.clone(), pace, samples, &device, &mut w, items)?;
            let log = w.log().since(&start);
            let made = made_in(kind, w.next - first, &log).map_err(|e| format!("{name}: {e}"))?;
            let done = h.blocks.last_mut().ok_or("no block after its run")?;
            done.items.extend(made);
        }
    }
    Ok(())
}

/// Runs the unit `cards:{unit}`.
pub(super) fn cards_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let size = cards_size(unit).ok_or_else(|| format!("no cards unit {unit}"))?;
    run(h, unit, size)
}

#[cfg(test)]
mod tests {
    //! The units, what a kind shows, the counters' check and the blocks.
    //! What draws runs only with `SPINEXT_REQUIRE_METAL=1`.

    use super::*;
    use crate::cards::Card;
    use crate::workloads::game::GamePace;
    use crate::workloads::{CARDS_UNITS, Params, Unit};

    /// The units have the sizes of their names, and the blocks their names
    /// and order.
    ///
    /// Catches: 4K's width with 1080p's height; two kinds of one name.
    #[test]
    fn the_units_and_blocks() {
        let sizes = CARDS_UNITS.map(|u| match u {
            Unit::Cards(name) => {
                let size = cards_size(name).unwrap();
                assert_eq!(name, format!("{}x{}", size.width, size.height));
                (size.width, size.height)
            }
            other => panic!("{other:?}"),
        });
        assert_eq!(sizes, [(1920, 1080), (3840, 2160)]);
        assert!(cards_size("1280x800").is_none());
        let of = |kind| {
            let name = move |timing| cards_name("3840x2160", kind, timing);
            timings(false).into_iter().map(name)
        };
        let names: Vec<String> = Kind::ALL.into_iter().flat_map(of).collect();
        assert_eq!(
            names,
            [
                "cards/3840x2160/card moved; metal in place; b2b warm",
                "cards/3840x2160/card moved; metal in place; paced 16.7 ms",
                "cards/3840x2160/blur kept; metal in place; b2b warm",
                "cards/3840x2160/blur kept; metal in place; paced 16.7 ms",
                "cards/3840x2160/blur made; metal in place; b2b warm",
                "cards/3840x2160/blur made; metal in place; paced 16.7 ms",
            ]
        );
    }

    /// At each step one card moves, by whole pixels, and every other is the
    /// same as in the scene's frame 0; the panel changes in `blur made`
    /// alone, and there only in its shapes' colours, each of them.
    ///
    /// Catches: a card left to drift; a colour that no longer changes.
    #[test]
    fn one_card_moves_and_one_kind_changes_the_panel() {
        for unit in ["1920x1080", "3840x2160"] {
            let size = cards_size(unit).unwrap();
            let (whole, cards) = (Cards::new(size), scene(size));
            let at = |cards: &Cards, f| {
                let mut out: Vec<Card> = Vec::new();
                cards.at(f, &mut out);
                out
            };
            let rest = cards.panel(0);
            for k in 1..=STEPS {
                let [a, b] = [k - 1, k].map(|k| at(&cards, FIRST + k));
                let mut moved = 0;
                for ((a, b), first) in a.iter().zip(&b).zip(at(&whole, 0)) {
                    if a.motion == Motion::Slide {
                        let by = b.position[0] - a.position[0];
                        assert!(by != 0.0 && by.fract() == 0.0, "{unit} {k}: {by}");
                        let position = a.position;
                        assert_eq!(Card { position, ..*b }, *a);
                        moved += 1;
                    } else {
                        let motion = Motion::Rest;
                        assert_eq!((a, *b), (b, Card { motion, ..first }));
                    }
                }
                assert_eq!(moved, 1);
                for kind in Kind::ALL {
                    let [a, b] = [k - 1, k].map(|k| kind.shown(&rest, k));
                    if kind != Kind::Made {
                        assert_eq!(a, b);
                        continue;
                    }
                    let shapes = a.shapes.iter().zip(&b.shapes);
                    assert!(shapes.clone().all(|(a, b)| a.color != b.color));
                    assert!(shapes.clone().all(|(a, b)| a.outline == b.outline));
                    let shapes = a.shapes.clone();
                    assert_eq!(Panel { shapes, ..b }, a);
                }
            }
        }
    }

    /// A blur made in one of three frames of `blur kept` is an error, and so
    /// is one left out in `blur made`, a shadow made again, and a pixel two
    /// levels off; one level off is counted.
    ///
    /// Catches: counters recorded and never compared; the two passes of a
    /// blur counted as two blurs.
    #[test]
    fn what_was_made_is_checked() {
        let log = |blurs, fragment_renders| PassLog {
            blurs,
            fragment_renders,
            ..PassLog::default()
        };
        let items = made_in(Kind::Made, 3, &log(6, 3)).unwrap();
        let value = |name: &str| items.iter().find(|(k, _)| k == name).map(|(_, v)| &v[..]);
        assert_eq!(value("run_frames"), Some("3"));
        assert_eq!(value("run_blurs_made"), Some("3"));
        assert_eq!(value("run_shadow_passes"), Some("0"));
        assert!(made_in(Kind::Made, 3, &log(4, 3)).is_err());
        assert!(made_in(Kind::Made, 3, &log(6, 2)).is_err());
        for kind in [Kind::Kept, Kind::Moved] {
            assert!(made_in(kind, 3, &log(0, 0)).is_ok());
            assert!(made_in(kind, 3, &log(2, 0)).is_err());
        }
        let shadows = PassLog {
            shadow_passes: 1,
            ..PassLog::default()
        };
        assert!(made_in(Kind::Kept, 3, &shadows).is_err());

        let want = [10, 20, 30, 255, 1, 2, 3, 255];
        assert_eq!(near(&want, &want), Ok((0, 0)));
        assert_eq!(near(&[10, 21, 29, 255, 1, 2, 3, 255], &want), Ok((1, 1)));
        assert!(near(&[10, 20, 30, 255, 1, 4, 3, 255], &want).is_err());
        assert!(near(&want[..4], &want).is_err());
    }

    /// The blocks go through the host, at a small surface, markers asked
    /// for: their names, rows, frames and items; the blur is made in the
    /// first frame alone or in each, by the items.
    ///
    /// Catches: a row left out; a stage's row of the fragment's render in
    /// place of the frame's.
    #[test]
    fn the_blocks_through_the_host() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: the_blocks_through_the_host: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let params = Params {
            b2b_samples: 2,
            paced_frames: 3,
            paced_warmup: 2,
            bench_markers: true,
            ..Params::default()
        };
        let mut h = Host::for_tests(params).unwrap();
        run(&mut h, "test", SurfaceSize::new(640, 400)).unwrap();
        assert_eq!(h.blocks.len(), 9);
        for (i, b) in h.blocks.iter().enumerate() {
            let timing = timings(true)[i % 3];
            let kind = Kind::ALL[i / 3];
            assert_eq!(b.name, cards_name("test", kind, timing));
            assert_eq!(b.frames.len(), [2, 3, 2][i % 3]);
            for f in &b.frames {
                let rows: Vec<&str> = f.rows.iter().map(|(k, _)| k.as_str()).collect();
                let base = [
                    "frame_wall",
                    "frame_cpu",
                    "prepare_wall",
                    "gpu_flush",
                    "gpu_fragments",
                    "gpu_effects",
                    "gpu_frame",
                ];
                assert_eq!(rows[..7], base, "{}", b.name);
                assert_eq!(rows.len(), if timing.sampled { 15 } else { 7 });
                for (row, value) in &f.rows[4..6] {
                    assert_eq!(*value > 0.0, kind == Kind::Made, "{}: {row}", b.name);
                }
            }
            let item = |name: &str| {
                let found = b.items.iter().find(|(k, _)| k == name);
                found.map(|(_, v)| v.as_str())
            };
            let paced = timing.pace == GamePace::Paced16;
            assert_eq!(item("period_ns"), paced.then_some("16666667"));
            for name in NAMES {
                let values = item(name).unwrap();
                println!("{}: {name} {values}", b.name);
                assert_eq!(values.split(',').count() as u64, STEPS + 1, "{name}");
            }
            let made = match kind {
                Kind::Moved => "0,0,0,0,0",
                Kind::Kept => "1,0,0,0,0",
                Kind::Made => "1,1,1,1,1",
            };
            assert_eq!(item("blurs_made"), Some(made));
            assert_eq!(item("blur_inputs_rendered"), Some(made));
            let run = item("run_blurs_made");
            let frames = item("run_frames");
            assert_eq!(
                run,
                if kind == Kind::Made {
                    frames
                } else {
                    Some("0")
                }
            );
        }
    }
}
