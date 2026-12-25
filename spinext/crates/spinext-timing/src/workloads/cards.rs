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
//! **Before timing** a whole wave, there and back, must equal `cpu`'s
//! frames, their effects by the CPU's passes, within the levels of 255 a
//! channel that the scene allows each pixel ([`allowed`]: at most 4 in `card
//! moved`, 5 in the others, and none where no effect is seen): the two
//! compute a blur and a shadow in different arithmetic, within a level, and
//! what is drawn over one another adds up. OQ-117 is to replace these bounds:
//! compare the effects' images, draw both frames from the same ones, and ask
//! for equality. Items:
//! `pixels`, with the largest bound; `untimed`; the counts [`NAMES`] of those
//! frames, joined by a comma, the largest difference (`cpu_diff_max`) and
//! the pixels more than a level off (`cpu_diff_over_1_px`) among them; the
//! host's; then, over all the frames after the check, warm-up included,
//! `run_frames` and what was made for them ([`made_in`]). That a blur was
//! kept, or made again in every frame, and that no raster was made, is
//! checked there as in the pixel check: a block of which it is not true is
//! an error.

use std::time::Instant;

use objc2::Message;
use shapeland_effects::{reach, working_level};
use spinext_core::{Color, Rect, Renderer, SurfaceSize, Target, TileSize};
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
use crate::cards::shadow::{Plan, join, meet, on_grid};
use crate::cards::{Card, Cards, Motion};
use crate::profile;

/// The scene's frame that is a block's frame 0: from there on the message
/// goes by at least a pixel at each step, most of it on the surface.
const FIRST: u64 = 120;

/// How much darker a step makes the panel's shapes in `blur made`, levels of
/// 255 a channel: well over what [`allowed`] gives, so that a frame with the
/// blur of the step before does not pass for its own.
const DARKER: u8 = 16;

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
                    let less = |c: u8| c.saturating_sub(DARKER * k as u8);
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

/// The number of shadows drawn over each pixel, row by row, and not hidden by
/// a card that covers all of it, on a surface of `size` with `cards`, back to
/// front.
fn shadows_over(cards: &[Card], size: SurfaceSize) -> Vec<u8> {
    let surface = Rect::of_surface(size);
    let width = size.width as usize;
    let mut over = vec![0u8; width * size.height as usize];
    // The pixels from `x0` to `x1` of row `y`, cut to the surface's width; the
    // row must be on it.
    let row = |y: i32, x0: i32, x1: i32| {
        let start = y as usize * width;
        let [x0, x1] = [x0, x1.max(x0)].map(|x| x.clamp(0, surface.x1) as usize);
        start + x0..start + x1
    };
    for card in cards {
        let plan = Plan::new(&card.shadow, card.position, card.scale);
        if let Some(plan) = plan.filter(|_| card.shadow_opacity > 0) {
            let on = meet(plan.footprint(), surface);
            for y in on.y0..on.y1 {
                over[row(y, on.x0, on.x1)].iter_mut().for_each(|n| *n += 1);
            }
        }
        let size = card.outline.size.map(|s| s * card.scale);
        let radius = card.outline.radius * card.scale;
        let radius = radius.min(0.5 * size[0].min(size[1]));
        let [x0, y0] = card.position.map(|v| {
            let (whole, parts) = on_grid(v);
            whole + f64::from(parts) / 256.0
        });
        let (x1, y1) = (x0 + size[0], y0 + size[1]);
        let rows = (y0.ceil() as i32).max(0)..(y1.floor() as i32).min(surface.y1);
        for y in rows {
            // How far the row's farther edge is into the corners' arcs, and
            // how much they take off it there: a quarter of a pixel more, as
            // the outline is only near the circle.
            let edge = f64::from(y);
            let into = (y0 + radius - edge).max(edge + 1.0 - (y1 - radius));
            let off = if into > 0.0 {
                radius - (radius * radius - into * into).max(0.0).sqrt() + 0.25
            } else {
                0.0
            };
            over[row(y, (x0 + off).ceil() as i32, (x1 - off).floor() as i32)].fill(0);
        }
    }
    over
}

/// The pixels that the blur of `panel` may reach: its shapes' bounds grown by
/// the kernel's reach and a texel.
fn reached(panel: &Panel) -> Rect {
    let by = reach(panel.sigma) as i32 + (1 << working_level(panel.sigma));
    let [x, y] = panel.origin;
    let bounds = panel.shapes.iter().map(|s| {
        let [w, h] = s.outline.size.map(|v| v.ceil() as i32);
        let [x, y] = [x + s.at[0], y + s.at[1]];
        Rect::new(x - by, y - by, x + w + by, y + h + by)
    });
    meet(bounds.reduce(join).unwrap_or_default(), panel.clip)
}

/// How far a channel of each pixel, row by row, of the distinct frame `k` of
/// `kind` on `size` may be from `cpu`'s, levels of 255.
///
/// The renderers' own arithmetic is the same; the images that the GPU's
/// passes and the CPU's make differ by at most a level a texel, as the
/// effects' tests hold them to, which the filter that draws them does not
/// enlarge. An image is drawn by
/// `out = src + div255(dst * (255 - a))`. Let `dst` be off by `e`.
///
/// - A shadow is an image of coverage: where that is a level higher, `src`
///   and `a` are each higher by 0 or 1, and the second term is lower by 0 or
///   1 for `a`. The two are opposite, so `out` is off by at most `e + 1`.
/// - The panel is an image of colours: a channel and `a` are each off by a
///   level and either way, so `out` is off by at most `e + 2`.
/// - A card is drawn from the same raster by both: `out` is off by at most
///   `e`, and by 0 where the card, which is opaque, covers the whole pixel.
///
/// So the bound is the number of shadows over a pixel since the last card
/// that covers it, and 2 more where the panel is, which is in front of
/// everything. A pixel's own and not the picture's largest, which would let a
/// wrong colour pass where nothing may differ: a pixel of no effect is equal.
fn allowed(kind: Kind, size: SurfaceSize, k: u64) -> Vec<u8> {
    let cards = scene(size);
    let mut now = Vec::new();
    cards.at(FIRST + k, &mut now);
    let mut levels = shadows_over(&now, size);
    if kind != Kind::Moved {
        let on = meet(reached(&cards.panel(0)), Rect::of_surface(size));
        let rows = levels.chunks_exact_mut(size.width as usize);
        for row in rows.take(on.y1 as usize).skip(on.y0 as usize) {
            row[on.x0 as usize..on.x1 as usize]
                .iter_mut()
                .for_each(|n| *n += 2);
        }
    }
    levels
}

/// `cpu` with the scene on it.
struct Reference {
    cpu: CpuRenderer,
    passes: CpuPasses,
    player: Player,
    size: SurfaceSize,
    tile: TileSize,
}

impl Reference {
    fn new(size: SurfaceSize, tile: TileSize) -> Result<Self, String> {
        let (mut cpu, mut passes) = (CpuRenderer::new(), CpuPasses::new());
        let player = Player::with_panel_of(&mut passes.on(&mut cpu), scene(size))?;
        Ok(Reference {
            cpu,
            passes,
            player,
            size,
            tile,
        })
    }

    /// The pixels of the distinct frame `k` with the panel `shown`.
    fn pixels(&mut self, k: u64, shown: &Panel) -> Result<Vec<u8>, String> {
        self.player.redraw();
        let on = &mut self.passes.on(&mut self.cpu);
        let frame = self.player.build_with(on, FIRST + k, shown, [0, 0])?;
        let mut target = Target::new(self.size);
        self.cpu
            .render(frame, self.tile, &mut target)
            .map_err(|e| format!("cpu: {e:?}"))?;
        self.player.release(&mut self.cpu)?;
        Ok(target.into_bytes())
    }
}

/// `cpu`'s pixels of the distinct frames of `kind` on `size`.
fn references(kind: Kind, size: SurfaceSize, tile: TileSize) -> Result<Vec<Vec<u8>>, String> {
    let mut cpu = Reference::new(size, tile)?;
    let rest = scene(size).panel(0);
    let mut all: Vec<Vec<u8>> = Vec::new();
    for k in 0..=STEPS {
        let bytes = cpu.pixels(k, &kind.shown(&rest, k))?;
        if all.last() == Some(&bytes) {
            return Err(format!("{}: a step that changes nothing", kind.name()));
        }
        all.push(bytes);
    }
    Ok(all)
}

/// How a frame differs from `cpu`'s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Off {
    /// The pixels that differ.
    pixels: u64,
    /// Those with a channel more than a level off.
    over_1: u64,
    /// The largest difference of a channel, levels of 255.
    most: u8,
}

/// How `got` differs from `cpu`'s `want`; an error if a channel of a pixel
/// does by more than that pixel's level of `allowed`. The error names the
/// pixel furthest beyond its own by its number, row by row from 0.
fn near(got: &[u8], want: &[u8], allowed: &[u8]) -> Result<Off, String> {
    if got.len() != want.len() || got.len() != 4 * allowed.len() {
        let (got, want, levels) = (got.len(), want.len(), allowed.len());
        return Err(format!(
            "{got} bytes, cpu's {want}, {levels} pixels' levels"
        ));
    }
    let mut all = Off::default();
    let mut far = 0u64;
    let mut worst = (0, 0, 0, 0);
    let [got, want] = [got, want].map(|bytes| bytes.as_chunks::<4>().0);
    for (i, ((a, b), &allowed)) in got.iter().zip(want).zip(allowed).enumerate() {
        if a != b {
            let off = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
            let off = off.unwrap_or(0);
            all.pixels += 1;
            all.over_1 += u64::from(off > 1);
            all.most = all.most.max(off);
            far += u64::from(off > allowed);
            let beyond = off.saturating_sub(allowed);
            if beyond > worst.0 {
                worst = (beyond, i, off, allowed);
            }
        }
    }
    if far > 0 {
        let (_, i, off, allowed) = worst;
        return Err(format!(
            "{far} pixels differ from cpu's by more than theirs may; pixel {i} by {off} levels \
             of 255, {allowed} allowed"
        ));
    }
    Ok(all)
}

/// The rasters made for frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rasters {
    /// The cards'.
    cards: u64,
    /// Those of the panel's shapes.
    panel: u64,
}

impl Rasters {
    /// Those made since `start`.
    fn since(self, start: Self) -> Self {
        Rasters {
            cards: self.cards - start.cards,
            panel: self.panel - start.panel,
        }
    }
}

/// The items of what was made for `frames` frames of `kind`, none of them a
/// block's first, by the passes' log of those frames and their rasters; an
/// error if a raster or a kept image was made again, or in `blur made` a
/// blur was not made in some frame.
fn made_in(
    kind: Kind,
    frames: u64,
    log: &PassLog,
    rasters: Rasters,
) -> Result<Vec<(String, String)>, String> {
    // A blur is two passes, one each way. The totals of a run tell of each
    // frame: a frame has one panel, and for it `Blurs::frame` renders the
    // input at most once and blurs at most once. So N of each in N frames is
    // one in every frame, and none can stand in for another's.
    let blurs = log.blurs / 2;
    let want = if kind == Kind::Made { frames } else { 0 };
    let made = [
        ("blurs_made", blurs, want),
        ("blur_inputs_rendered", log.fragment_renders, want),
        ("shadow_passes", log.shadow_passes, 0),
        ("card_rasters_made", rasters.cards, 0),
        ("panel_rasters_made", rasters.panel, 0),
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
    /// The rasters made for all the frames.
    rasters: Rasters,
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
            rasters: Rasters::default(),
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
        self.rasters.cards += self.player.counts().rasters_made;
        self.rasters.panel += self.player.panel_rasters_made();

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
/// was made for it, of the shadows' images, the rasters of the cards and of
/// the panel's shapes and the blur (`blur_inputs_rendered`: renders of what
/// the blur is of), with the passes; the bytes held after it, of the shadows'
/// images, of the blur's two images and of its scratch; the renderer's key
/// candidates and keys left out under opaque ones; how it differs from
/// `cpu`'s: the pixels, those more than a level off, and the largest
/// difference of a channel.
const NAMES: [&str; 20] = [
    "instances",
    "cards",
    "shadows",
    "shadow_images_made",
    "shadow_passes",
    "card_rasters_made",
    "panel_rasters_made",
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
    "cpu_diff_over_1_px",
    "cpu_diff_max",
];

/// The frames of `kind` on `size` after the check of a whole wave (`name` in
/// errors) against `want`, `cpu`'s pixels of each distinct frame, and the
/// block's items.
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
    let allowed: Vec<Vec<u8>> = (0..=STEPS).map(|k| allowed(kind, size, k)).collect();
    for f in 0..=2 * STEPS {
        let fail = |e: String| format!("{name}: frame {f}: {e}");
        let (start, rasters) = (w.log(), w.rasters);
        w.setup().map_err(fail)?;
        w.frame().map_err(fail)?;
        let log = w.log().since(&start);
        let got = w.last.as_ref().map(InPlace::pixels).unwrap_or_default();
        let k = tri(f, STEPS) as usize;
        let off = near(&got, &want[k], &allowed[k]).map_err(fail)?;
        let rasters = w.rasters.since(rasters);
        let c = w.player.counts();
        let blur_bytes = w.player.blurs().map_or(0, |b| b.bytes());
        if (blur_bytes > 0) != (kind != Kind::Moved) {
            // Without its effect the panel would be drawn as it is.
            return Err(fail(format!("a blur of {blur_bytes} bytes")));
        }
        if f > 0 {
            // Frame 0 makes everything.
            made_in(kind, 1, &log, rasters).map_err(fail)?;
        }
        counts.push([
            w.player.frame().instances.len() as u64,
            c.cards,
            c.shadows,
            c.images_made,
            log.shadow_passes,
            rasters.cards,
            rasters.panel,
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
            off.pixels,
            off.over_1,
            off.most.into(),
        ]);
    }
    let most = allowed.iter().flatten().max().copied().unwrap_or(0);
    let mut items = pixels_item(&format!(
        "frames 0 to {}, every distinct one there and back, each pixel within the levels of 255 \
         of cpu's that the effects on it allow, at most {most}",
        2 * STEPS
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
            let (start, first, rasters) = (w.log(), w.next, w.rasters);
            let (pace, samples) = timing.pace.plan(&h.params);
            let device = w.r.device().retain();
            h.block(name.clone(), pace, samples, &device, &mut w, items)?;
            let log = w.log().since(&start);
            let made = made_in(kind, w.next - first, &log, w.rasters.since(rasters))
                .map_err(|e| format!("{name}: {e}"))?;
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
    use crate::cards::panel::Shape;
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
                    let changes = |(a, b): (&Shape, &Shape)| {
                        let pairs = a.color.to_bytes().into_iter().zip(b.color.to_bytes());
                        pairs.map(|(a, b)| a.abs_diff(b)).max() == Some(DARKER)
                    };
                    assert!(shapes.clone().all(changes));
                    assert!(shapes.clone().all(|(a, b)| a.outline == b.outline));
                    let shapes = a.shapes.clone();
                    assert_eq!(Panel { shapes, ..b }, a);
                }
            }
        }
    }

    /// What a pixel may be off by, from the scene: four shadows over one
    /// another where the panel is not, three beneath it and 2 for itself.
    ///
    /// Catches: a card that hides nothing beneath it, or more than its
    /// corners; the panel's 2 left out, or added where it is not.
    #[test]
    fn the_bound_is_the_scenes() {
        let allowed = |kind, size| {
            let of_frames = (0..=STEPS).flat_map(|k| allowed(kind, size, k));
            of_frames.max().unwrap()
        };
        for unit in ["1920x1080", "3840x2160"] {
            let size = cards_size(unit).unwrap();
            assert_eq!(allowed(Kind::Moved, size), 4, "{unit}");
            assert_eq!(allowed(Kind::Kept, size), 5, "{unit}");
            assert_eq!(allowed(Kind::Made, size), 5, "{unit}");
        }

        // A card alone, and two in the same place: its middle hides every
        // shadow beneath it, its rounded corner none.
        let size = cards_size("1920x1080").unwrap();
        let mut cards = Vec::new();
        scene(size).at(0, &mut cards);
        let back = cards[0];
        let all = Rect::of_surface(size);
        let [x, y] = back.position.map(|v| v as i32);
        let [w, h] = back.outline.size.map(|v| v as i32);
        let middle = Rect::new(x + w / 2, y + h / 2, x + w / 2 + 1, y + h / 2 + 1);
        let corner = Rect::new(x, y, x + 1, y + 1);
        // The largest of any pixel, and of any in `within`.
        let shadows_over = |cards: &[Card], size: SurfaceSize, within: Rect| {
            let over = shadows_over(cards, size);
            [all, within].map(|r| {
                let of_row = |y| (r.x0..r.x1).map(move |x| (y * all.x1 + x) as usize);
                let pixels = (r.y0..r.y1).flat_map(of_row);
                pixels.map(|i| over[i]).max().unwrap()
            })
        };
        assert_eq!(shadows_over(&[], size, all), [0, 0]);
        assert_eq!(shadows_over(&[back], size, all), [1, 1]);
        assert_eq!(shadows_over(&[back], size, middle), [1, 0]);
        assert_eq!(shadows_over(&[back], size, corner), [1, 1]);
        assert_eq!(shadows_over(&[back, back], size, middle), [2, 0]);
        let unseen = Card {
            shadow_opacity: 0,
            ..back
        };
        assert_eq!(shadows_over(&[back, unseen], size, corner), [1, 1]);
    }

    /// A pixel is held to its own bound in every frame: three levels off are
    /// refused where no effect is and beneath a single shadow, and pass
    /// beneath three; one level is refused where no effect is.
    ///
    /// Catches: one bound for a whole picture, or for a whole block's frames.
    #[test]
    fn a_pixel_has_its_own_bound() {
        let size = cards_size("1920x1080").unwrap();
        for kind in Kind::ALL {
            for k in 0..=STEPS {
                let levels = allowed(kind, size, k);
                let want = vec![100; 4 * levels.len()];
                let check = |level: u8, by: u8| {
                    let i = levels.iter().position(|l| *l == level).unwrap();
                    let mut got = want.clone();
                    got[4 * i + 1] += by;
                    near(&got, &want, &levels).map(|off| off.most)
                };
                assert!(check(0, 3).is_err(), "{kind:?} {k}");
                assert!(check(0, 1).is_err(), "{kind:?} {k}");
                assert!(check(1, 3).is_err(), "{kind:?} {k}");
                assert_eq!(check(1, 1), Ok(1), "{kind:?} {k}");
                assert_eq!(check(3, 3), Ok(3), "{kind:?} {k}");
            }
        }
    }

    /// A frame of `blur made` with the blur of the step before is refused by
    /// the bound, at every step there and back, and its own is not.
    ///
    /// Catches: a step of colour so small that a stale blur passes.
    #[test]
    fn a_blur_a_step_old_is_refused() {
        let (size, kind) = (SurfaceSize::new(640, 400), Kind::Made);
        let mut cpu = Reference::new(size, TileSize::T16).unwrap();
        let rest = scene(size).panel(0);
        for k in 0..=STEPS {
            let bound = allowed(kind, size, k);
            let own = cpu.pixels(k, &kind.shown(&rest, k)).unwrap();
            for old in [k.wrapping_sub(1), k + 1] {
                if old <= STEPS {
                    let stale = cpu.pixels(k, &kind.shown(&rest, old)).unwrap();
                    assert!(near(&stale, &own, &bound).is_err(), "{old} at {k}");
                }
            }
            let again = cpu.pixels(k, &kind.shown(&rest, k)).unwrap();
            assert_eq!(near(&again, &own, &bound), Ok(Off::default()));
        }
    }

    /// A blur made in one of three frames of `blur kept` is an error, and so
    /// is one left out in `blur made`, a shadow made again, a raster of a
    /// card or of the panel, and a pixel further off than allowed; what is
    /// off by less is counted.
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
        let made_in = |kind, log: &PassLog| made_in(kind, 3, log, Rasters::default());
        let items = made_in(Kind::Made, &log(6, 3)).unwrap();
        let value = |name: &str| items.iter().find(|(k, _)| k == name).map(|(_, v)| &v[..]);
        assert_eq!(value("run_frames"), Some("3"));
        assert_eq!(value("run_blurs_made"), Some("3"));
        for name in ["shadow_passes", "card_rasters_made", "panel_rasters_made"] {
            assert_eq!(value(&format!("run_{name}")), Some("0"), "{name}");
        }
        assert!(made_in(Kind::Made, &log(4, 3)).is_err());
        assert!(made_in(Kind::Made, &log(6, 2)).is_err());
        for kind in [Kind::Kept, Kind::Moved] {
            assert!(made_in(kind, &log(0, 0)).is_ok());
            assert!(made_in(kind, &log(2, 0)).is_err());
        }
        let shadows = PassLog {
            shadow_passes: 1,
            ..PassLog::default()
        };
        assert!(made_in(Kind::Kept, &shadows).is_err());
        for (cards, panel) in [(1, 0), (0, 1)] {
            let rasters = Rasters { cards, panel };
            assert!(super::made_in(Kind::Kept, 3, &log(0, 0), rasters).is_err());
        }

        let want = [10, 20, 30, 255, 1, 2, 3, 255];
        let off = |pixels, over_1, most| -> Result<Off, String> {
            Ok(Off {
                pixels,
                over_1,
                most,
            })
        };
        assert_eq!(near(&want, &want, &[0, 0]), off(0, 0, 0));
        assert_eq!(
            near(&[10, 21, 29, 255, 1, 2, 3, 255], &want, &[1, 0]),
            off(1, 0, 1)
        );
        let further = [10, 21, 30, 255, 1, 4, 3, 255];
        assert_eq!(near(&further, &want, &[1, 2]), off(2, 1, 2));
        assert!(near(&further, &want, &[2, 1]).is_err());
        assert!(near(&want[..4], &want, &[4, 4]).is_err());
        assert!(near(&want, &want, &[4]).is_err());
    }

    /// The pixel check of every kind at the units' own sizes, untimed.
    ///
    /// Catches: a bound that holds at a small size alone; a blur or a shadow
    /// refused for its size.
    #[test]
    #[ignore = "blurs and draws 5 frames of 3 kinds on cpu at each size. SPINEXT_REQUIRE_METAL=1 \
                cargo test --offline --release -p spinext-timing --features app-blocks --lib \
                real_sizes -- --ignored --nocapture"]
    fn cards_at_their_real_sizes() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: cards_at_their_real_sizes: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let tile = TileSize::T16;
        for unit in ["1920x1080", "3840x2160"] {
            let size = cards_size(unit).unwrap();
            for kind in Kind::ALL {
                let want = references(kind, size, tile).unwrap();
                let (_, items) = checked(unit, (kind, size), &want, tile, false).unwrap();
                println!("{unit} {kind:?}: {items:?}");
            }
        }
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
                assert_eq!(values.split(',').count() as u64, 2 * STEPS + 1, "{name}");
            }
            let made = match kind {
                Kind::Moved => "0,0,0,0,0,0,0,0,0",
                Kind::Kept => "1,0,0,0,0,0,0,0,0",
                Kind::Made => "1,1,1,1,1,1,1,1,1",
            };
            for name in ["card_rasters_made", "panel_rasters_made"] {
                let (first, rest) = item(name).unwrap().split_once(',').unwrap();
                assert_ne!(first, "0", "{}: {name}", b.name);
                assert!(rest.split(',').all(|n| n == "0"), "{}: {name}", b.name);
                assert_eq!(item(&format!("run_{name}")), Some("0"));
            }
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
