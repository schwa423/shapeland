// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `game` blocks (design/020 section 6), macOS and the feature
//! `app-blocks` only: a side-scrolling scene, `metal` rendering in place,
//! offscreen, driven on `FlatRenderer` directly as `frame-gpuflat-metal` is
//! (`workloads/flat_metal/gpuflat.rs`): each path uploaded once a level (`upload_flat`),
//! placed in a frame (`place_figures`, `validate_placed`), one
//! `rasterize_placed_all` of the frame's new fills, `render_in_place` of the
//! whole surface, `wait()`. A unit ([`super::GAME_UNITS`]) carries its
//! surface size; `--size` does not apply.
//!
//! The scene is made of a picture 200 units square, the Tiger's 182 fills
//! in paint order ([`Art`]). W × H is the surface, s = H / 1080, camera the
//! camera's place ([`camera`]) at frame f. Back to front ([`Scene`]):
//!
//! | Part | Content | Place |
//! |---|---|---|
//! | sky | one opaque rectangle ([`SKY`]) | the surface |
//! | layers 1 to 5 | the picture at the height 0.40, 0.45, 0.50, 0.55, 0.60 of H, on the surface's bottom edge, side by side at a pitch of ⌈height⌉ px ([`layer_pitch`]) | from [`layer_x`], which starts at −⌊0.2 k height⌋ and moves by 0.1, 0.2, 0.3, 0.5, 0.7 of the camera |
//! | playfield | 500 instances of 20 fills, 0, 9, ..., 171, the picture 0.25 H high | [`playfield_at`]: 50 a row, less the camera, modulo W |
//! | characters | 8, each the 91 even-numbered fills, the picture 200 s high | centred at [`character_centre`], turned by [`character_angle`] |
//!
//! The units `meadow-...` are another scene, a drawn one, with blocks of its
//! own: [`meadow`].
//!
//! In a unit `hills-...` five opaque hills ([`hill_path`], [`GREENS`]) stand
//! for the layers, from [`hill_x`].
//!
//! | Policy | Camera's step | Layers and playfield | Rasters a frame makes |
//! |---|---|---|---|
//! | `whole` | 10 px | their rasters made at set-up; instances move | the characters' 728 |
//! | `snap` | 2.5 px | their rasters made at set-up; instances move to the nearest whole pixel ([`snapped`]) | the characters' 728 |
//! | `phase` | 2.5 px | a raster set for each fraction of a pixel they come to ([`layer_phases`], [`playfield_phases`]), made at set-up; instances name the frame's | the characters' 728 |
//! | `remade` | 2.5 px | placed at their offset | every fill but the sky |
//!
//! Every offset of the last three is an exact quarter of a pixel: 2.5 px
//! times the layers' shares is 0.25, 0.5, 0.75, 1.25 and 1.75. `phase`
//! holds 18 sets of the layers' and two of the playfield's. Each policy but
//! `snap` also runs paced, a frame every 16.7 ms and every 8.33.
//!
//! A scrolled raster is placed at its offset's fraction of a pixel, and its
//! instances carry the whole pixels (`split`): of a camera on whole pixels
//! the fraction is 0, so `whole`'s set-up rasters serve every frame.
//!
//! The camera is at step · tri(f), tri the wave 0, 1, ..., 64, 63, ..., 0,
//! ... ([`super::app_text::tri`]), f counting from 0 at the block's first
//! check frame. The characters' rasters are released after their frame;
//! `remade`'s other rasters after the next frame's render, so that after a
//! frame a block holds the sky's, and the layers' and the playfield's that
//! the frame placed. The rasters made at set-up, every set of `phase`'s
//! among them, are flushed there, so no frame's flush holds them, and are
//! held from then on; `rasters_held` and `raster_bytes` count them.
//!
//! READING: a fill is flattened at the smallest power of two at or above
//! ‖M‖_F, its matrix's Frobenius norm, √2 times its scale ([`level`]):
//! design/017's level, which section 6 names. Section 6's words "its scale",
//! taken literally, do not serve: `place_figures` refuses a level below
//! ‖M‖_F (R19b G2), and so layers 4 and 5 and the characters at both sizes.
//!
//! READING: a layer draws the copies whose slot, a pitch wide, meets the
//! surface ([`layer_copies`]). The Tiger's ink lies within its square's
//! sides, so no other copy would show.
//!
//! READING: a playfield instance's (x, y) is where the picture's corner
//! lands, not the fill's box; the instances have no group (the Tiger's one
//! group has opacity 255 and no clip, so P6 allows it) and clip to the
//! surface.
//!
//! Rows, microseconds: `frame_wall`; `frame_cpu` (the measuring thread's);
//! `prepare_wall`, the placing; `gpu_flush` (the frame's flushes in command
//! buffers of their own, design/019 section 8) and `gpu_frame` (the
//! render's command buffer and `gpu_flush`). Early flushes stay at the
//! renderer's default.
//!
//! A frame's releases may leave the raster pool due for a compaction (its
//! holes larger than what it holds), which the renderer encodes with its
//! next flush, the next frame's: its GPU time is in that frame's
//! `gpu_frame`, and in its `gpu_flush` where the flush is early. The item
//! `compactions` counts those of the timed frames. `remade` and the hills'
//! unit see most of them: `remade` releases nearly all it holds each frame,
//! and beside the hills the pool holds little for the characters' holes to
//! exceed; `whole`'s layers of Tigers stay and are large, so that several
//! frames' releases go by before one.
//!
//! `pieces_bound` is the renderer's bound of a fill's pieces before it is
//! rasterized, about twice the true count. The design's estimates are of
//! true counts, and low at 1920 × 1080: the layers have 0.72 million pieces
//! where it says 0.6, the characters 251 thousand where it says 164 to 180.
//!
//! **Before timing** ([`game_checked`]), the frames 0 and 1 must equal
//! `simd`'s of the same fills byte for byte; the timed frames, warm-up
//! included, go on from frame 2. Items: `pixels`, then [`GameCounts`]'
//! fields by their names over the two frames, joined by a comma; then the
//! host's, then `compactions`. `phase`'s two frames must equal `remade`'s
//! too; `snap` has the item `snap_diff_px`, the pixels in which each of its
//! two frames differs from `remade`'s (none in frame 0, whose offsets are
//! whole).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use objc2::Message;
use spinext_core::flat::{
    FlatFigures, PlacedBounds, place_figures, validate_flat, validate_placed,
};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Color, Error, Fill, FillRule, FlatPath, Frame, Instance, Intermediates, Path, PathCommand,
    Placed, Point, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize, Transform, flatten,
    place, transform_flat,
};
use spinext_metal::renderer::testing::Hooks;
use spinext_metal::renderer::{InPlace, MetalRenderer};
use spinext_simd::SimdRenderer;
use spinext_testkit::flat::level_for;

use super::app_counts::RatioPair;
use super::app_text::tri;
use super::bench_blocks::load_unit;
use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::{metal, pixels_item, plain_measures};
use super::{Params, ordered_blocks};
use crate::demo::frame::DemoScene;
use crate::profile;

/// The side of an [`Art`]'s square, units: the Tiger's.
pub const ART: f64 = 200.0;

/// The layers of a scene, numbered 1 to 5, back to front.
pub const LAYERS: usize = 5;

/// The playfield's instances.
pub const PLAYFIELD: usize = 500;

/// The characters.
pub const CHARACTERS: usize = 8;

/// The sky's colour, opaque.
pub const SKY: Color = Color::new(150, 200, 240, 255);

/// The hills' colours, opaque, the layers' 1 to 5.
pub const GREENS: [Color; LAYERS] = [
    Color::new(150, 190, 150, 255),
    Color::new(115, 170, 110, 255),
    Color::new(80, 150, 75, 255),
    Color::new(50, 125, 50, 255),
    Color::new(25, 95, 30, 255),
];

/// How a block's layers and playfield scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Whole-pixel offsets: instances move, nothing of them rasterized.
    Whole,
    /// `Remade`'s offsets, each rounded to a whole pixel ([`snapped`]):
    /// instances move, nothing of them rasterized.
    Snap,
    /// `Remade`'s offsets: a raster set for each fraction of a pixel a
    /// layer, or the playfield, comes to ([`layer_phases`],
    /// [`playfield_phases`]), made at set-up; instances name the frame's.
    Phase,
    /// Every layer and the playfield placed at its offset and rasterized
    /// each frame.
    Remade,
}

/// When a block's frames start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GamePace {
    /// Back to back: `b2b_samples` frames after the host's warm-up.
    B2b,
    /// At 60 Hz, a frame every [`SLOW`] ns.
    Paced16,
    /// At 120 Hz, a frame every [`FAST`] ns.
    Paced8,
}

impl GamePace {
    /// What a block's name says of it.
    pub(super) fn name(self) -> &'static str {
        match self {
            GamePace::B2b => "b2b warm",
            GamePace::Paced16 => "paced 16.7 ms",
            GamePace::Paced8 => "paced 8.33 ms",
        }
    }

    /// [`GameBlock::plan`] of a block of this pace.
    pub(super) fn plan(self, p: &Params) -> (Pace, usize) {
        let period_ns = match self {
            GamePace::B2b => return (Pace::B2b, p.b2b_samples),
            GamePace::Paced16 => SLOW,
            GamePace::Paced8 => FAST,
        };
        let warmup = p.paced_warmup;
        (Pace::Paced { period_ns, warmup }, p.paced_frames)
    }
}

/// The period of `paced 16.7 ms`, nanoseconds.
pub const SLOW: u64 = 16_666_667;

/// The period of `paced 8.33 ms`, nanoseconds.
pub const FAST: u64 = 8_333_333;

/// One block of a `game` unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameBlock {
    /// The layers' policy.
    pub policy: Policy,
    /// Its frames' pace.
    pub pace: GamePace,
}

impl GameBlock {
    /// The block's name in the unit `unit` (`1920x1080`, ...):
    /// `game/{unit}/{policy}; metal in place; {b2b warm|paced 16.7 ms|paced
    /// 8.33 ms}`.
    pub fn name(&self, unit: &str) -> String {
        let policy = match self.policy {
            Policy::Whole => "whole",
            Policy::Snap => "snap",
            Policy::Phase => "phase",
            Policy::Remade => "remade",
        };
        let pace = self.pace.name();
        format!("game/{unit}/{policy}; metal in place; {pace}")
    }

    /// The host's pace for the block, and its timed frames: `b2b_samples`
    /// back to back; paced, `paced_frames` after `paced_warmup` at the
    /// block's own period.
    ///
    /// READING: `Params::period_ns` does not apply, as in `first-heavy`: a
    /// block's name gives its period.
    pub(super) fn plan(&self, p: &Params) -> (Pace, usize) {
        self.pace.plan(p)
    }
}

/// The blocks of a `game` unit in the listed order (design/020 section 7; a
/// run with an odd rotation reverses it): `whole`, `remade`, `snap` and
/// `phase` back to back, then `whole`, `remade` and `phase` paced at 16.7
/// ms, then at 8.33.
///
/// READING: section 6 gives the names and their number, 10, not their
/// order. `phase` is next to `snap`, which it is read over.
pub fn game_blocks() -> Vec<GameBlock> {
    use {GamePace::*, Policy::*};
    let of = |pace, policies: &[Policy]| -> Vec<GameBlock> {
        let block = |&policy| GameBlock { policy, pace };
        policies.iter().map(block).collect()
    };
    let paced = [Whole, Remade, Phase];
    [
        of(B2b, &[Whole, Remade, Snap, Phase]),
        of(Paced16, &paced),
        of(Paced8, &paced),
    ]
    .concat()
}

/// The surface of the unit `unit` (a name of [`super::GAME_UNITS`] after
/// `game:`) and whether hills stand for its layers; `None` for another.
pub fn game_unit(unit: &str) -> Option<(SurfaceSize, bool)> {
    match unit {
        "1920x1080" => Some((SurfaceSize::new(1920, 1080), false)),
        "3840x2160" => Some((SurfaceSize::new(3840, 2160), false)),
        "hills-1920x1080" => Some((SurfaceSize::new(1920, 1080), true)),
        _ => None,
    }
}

/// Section 7's pair of the hills' unit: its `whole` over the Tigers' at the
/// same size, on `frame_wall`, `frame_cpu` and `gpu_frame`.
///
/// READING: section 7 names no row. `prepare_wall` is the same work on both
/// sides, and so is what an early flush makes, `gpu_flush`.
pub(super) fn hills_over_tigers() -> Vec<RatioPair> {
    let whole = GameBlock {
        policy: Policy::Whole,
        pace: GamePace::B2b,
    };
    vec![RatioPair {
        num: whole.name("hills-1920x1080"),
        den: whole.name("1920x1080"),
        rows: ["frame_wall", "frame_cpu", "gpu_frame"]
            .map(String::from)
            .into(),
    }]
}

/// Section 7's pair of each unit: `phase` over `snap`, back to back, on
/// `frame_wall`, `frame_cpu` and `gpu_frame`.
///
/// READING: every unit's; the rows are [`hills_over_tigers`]' and for its
/// reason. `snap` has no paced block.
pub(super) fn phase_over_snap() -> Vec<RatioPair> {
    let of = |policy, unit| {
        let pace = GamePace::B2b;
        GameBlock { policy, pace }.name(unit)
    };
    ["1920x1080", "3840x2160", "hills-1920x1080"]
        .map(|unit| RatioPair {
            num: of(Policy::Phase, unit),
            den: of(Policy::Snap, unit),
            rows: ["frame_wall", "frame_cpu", "gpu_frame"]
                .map(String::from)
                .into(),
        })
        .into()
}

// ---------------------------------------------------------------- the scene

/// The camera's wave turns after this many steps.
const STEPS: u64 = 64;

/// The layers' heights, hundredths of H.
const HEIGHTS: [u32; LAYERS] = [40, 45, 50, 55, 60];

/// The layers' shares of the camera's way, tenths.
const TENTHS: [f64; LAYERS] = [1.0, 2.0, 3.0, 5.0, 7.0];

/// The hills' b and λ, the first a share of H down, the second of W.
const HILLS: [[f64; 2]; LAYERS] = [
    [0.35, 0.9],
    [0.45, 0.7],
    [0.55, 0.5],
    [0.65, 0.4],
    [0.75, 0.3],
];

/// The playfield's fills: every ninth of the picture's.
const PLAYED: usize = 20;

/// The playfield's height, a share of H.
const PLAYFIELD_HEIGHT: f64 = 0.25;

/// The playfield's instances a row.
const COLUMNS: usize = 50;

/// The camera's place at frame `f` under `policy`, pixels: its step times
/// tri(f), n = 64.
pub fn camera(policy: Policy, f: u64) -> f64 {
    let step = match policy {
        Policy::Whole => 10.0,
        Policy::Snap | Policy::Phase | Policy::Remade => 2.5,
    };
    step * tri(f, STEPS) as f64
}

/// The whole pixel `snap` draws at for an offset `x`: the nearest, a half
/// up (to the right), so ⌊x + 0.5⌋, on either side of 0.
///
/// READING: section 6 says "rounded to whole pixels". What is rounded is
/// each x of [`layer_copies`], [`playfield_at`] and [`hill_x`], after the
/// playfield's modulo: an instance at W - 0.5 goes to W, off the surface.
pub fn snapped(x: f64) -> i32 {
    (x + 0.5).floor() as i32
}

/// The fractions of a pixel `x` comes to over the wave of the camera on
/// 2.5 px a step, ascending, each once.
fn phases(x: impl Fn(f64) -> f64) -> Vec<f64> {
    let mut out: Vec<f64> = (0..=STEPS)
        .map(|f| split(x(camera(Policy::Phase, f))).1)
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// The fractions of a pixel layer `k`, or the hill in its place, comes to
/// with the camera on 2.5 px a step, ascending: the sets `phase` holds.
/// Layer 2 moves by half pixels, so by two; the others by odd quarters.
pub fn layer_phases(k: usize) -> Vec<f64> {
    // A layer starts on a whole pixel, as a hill does at 0.
    phases(|camera| hill_x(k, camera))
}

/// [`layer_phases`] of the playfield, which moves by the camera's 2.5 px.
pub fn playfield_phases() -> Vec<f64> {
    // The columns and W are whole pixels.
    phases(|camera| -camera)
}

/// The level a fill of the picture at `scale` px a unit is flattened at:
/// the smallest power of two at or above √2 · `scale`, ‖M‖_F of its scaling
/// or of its scaling and rotation.
pub fn level(scale: f64) -> f64 {
    level_for(std::f64::consts::SQRT_2 * scale)
}

/// Layer `k` (1 to 5)'s height, pixels.
pub fn layer_height(k: usize, size: SurfaceSize) -> f64 {
    f64::from(HEIGHTS[k - 1] * size.height) / 100.0
}

/// The pixels from a copy of layer `k`'s picture to the next: its height
/// rounded up.
pub fn layer_pitch(k: usize, size: SurfaceSize) -> i32 {
    (HEIGHTS[k - 1] * size.height).div_ceil(100) as i32
}

/// Layer `k`'s share of the camera's way, exact where a quarter of a pixel
/// holds it.
fn share(k: usize, camera: f64) -> f64 {
    TENTHS[k - 1] * camera / 10.0
}

/// The left edge of layer `k`'s first copy with the camera at `camera`:
/// −⌊0.2 k height⌋ less the layer's share of the camera's way. Exact for a
/// camera on quarters of a pixel whose share is on quarters too.
pub fn layer_x(k: usize, size: SurfaceSize, camera: f64) -> f64 {
    // 0.2 k height, in whole numbers.
    let start = k as u32 * HEIGHTS[k - 1] * size.height / 500;
    -f64::from(start) - share(k, camera)
}

/// The left edges of the copies of layer `k` drawn with the camera at
/// `camera`, left to right: of the row that starts at [`layer_x`], those
/// whose slot, a pitch wide, meets the surface.
pub fn layer_copies(k: usize, size: SurfaceSize, camera: f64) -> Vec<f64> {
    let (start, pitch) = (layer_x(k, size, camera), f64::from(layer_pitch(k, size)));
    (0..)
        .map(|n| start + f64::from(n) * pitch)
        .skip_while(|x| x + pitch <= 0.0)
        .take_while(|&x| x < f64::from(size.width))
        .collect()
}

/// Where the playfield's instance `i` puts the picture's corner with the
/// camera at `camera`: ((i mod 50)⌊W/50⌋ less the camera, modulo W;
/// ⌊i/50⌋⌊H/10⌋).
pub fn playfield_at(i: usize, size: SurfaceSize, camera: f64) -> [f64; 2] {
    let (column, row) = ((i % COLUMNS) as u32, (i / COLUMNS) as u32);
    let x = f64::from(column * (size.width / COLUMNS as u32)) - camera;
    [
        x.rem_euclid(f64::from(size.width)),
        f64::from(row * (size.height / 10)),
    ]
}

/// The centre of character `c` (0 to 7): ((c + 0.5) W/8, 0.75 H).
pub fn character_centre(c: usize, size: SurfaceSize) -> [f64; 2] {
    [
        (c as f64 + 0.5) * f64::from(size.width) / CHARACTERS as f64,
        0.75 * f64::from(size.height),
    ]
}

/// The angle character `c` is turned by at frame `f`, radians, from the x
/// axis towards the y axis: 0.2 sin(2π(f + 2c)/16).
pub fn character_angle(c: usize, f: u64) -> f64 {
    let sixteenths = (f + 2 * c as u64) % 16;
    0.2 * (std::f64::consts::TAU * sixteenths as f64 / 16.0).sin()
}

/// Hill `k`'s left edge with the camera at `camera`: the layer's share of
/// the camera's way to the left.
///
/// READING: a hill starts at 0; the layers' starts are of their pictures.
pub fn hill_x(k: usize, camera: f64) -> f64 {
    -share(k, camera)
}

/// Hill `k`'s outline: from x = 0 to 2 W every 16 px, y = H (b − 0.08
/// (sin(2πx/λ) + 0.5 sin(5.4πx/λ))), closed along the surface's bottom edge.
pub fn hill_path(k: usize, size: SurfaceSize) -> Path {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let [b, wave] = HILLS[k - 1];
    let mut commands = vec![PathCommand::MoveTo(Point::new(0.0, h))];
    commands.extend((0..=2 * size.width / 16).map(|i| {
        let x = 16.0 * f64::from(i);
        let a = std::f64::consts::PI * x / (wave * w);
        let y = h * (b - 0.08 * ((2.0 * a).sin() + 0.5 * (5.4 * a).sin()));
        PathCommand::LineTo(Point::new(x, y))
    }));
    commands.push(PathCommand::LineTo(Point::new(2.0 * w, h)));
    commands.push(PathCommand::Close);
    Path { commands }
}

/// The sky's outline: the surface.
fn sky_path(size: SurfaceSize) -> Path {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    Path {
        commands: vec![
            PathCommand::MoveTo(Point::new(0.0, 0.0)),
            PathCommand::LineTo(Point::new(w, 0.0)),
            PathCommand::LineTo(Point::new(w, h)),
            PathCommand::LineTo(Point::new(0.0, h)),
            PathCommand::Close,
        ],
    }
}

/// A fill of an [`Art`].
#[derive(Clone, Debug, PartialEq)]
pub struct ArtFill {
    /// The path and rule, the path's points less `anchor`.
    pub fill: Fill,
    /// What the path's points are relative to, units.
    pub anchor: [f64; 2],
    /// Its colour.
    pub color: Color,
    /// Its opacity.
    pub opacity: u8,
}

/// A picture [`ART`] units square: its fills in paint order. The parts of
/// a scene name them by their place, 0 the first painted.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    /// The fills: 182, the Tiger's count, which the parts' numbers assume.
    pub fills: Vec<ArtFill>,
}

/// The fills of a [`Scene`]'s picture.
pub const ART_FILLS: usize = 182;

impl Art {
    /// The picture of a scene the demo loaded. An error unless it is
    /// [`ART`] units square and every group is one P6 lets go (opacity 255,
    /// no clip): the parts place its instances without a group.
    pub fn of(demo: &DemoScene) -> Result<Art, String> {
        let desc = &demo.desc;
        if demo.home != [0.0, 0.0, ART, ART] {
            return Err(format!(
                "scene {}: its square is {:?}, not {ART} units a side from (0, 0)",
                demo.name, demo.home
            ));
        }
        if let Some(g) = desc
            .frame
            .groups
            .iter()
            .position(|g| g.opacity != 255 || g.clip.is_some())
        {
            return Err(format!(
                "scene {}: group {} has an opacity or a clip",
                demo.name,
                g + 1
            ));
        }
        let fills = desc
            .frame
            .instances
            .iter()
            .map(|i| {
                let missing = || format!("scene {}: no {}", demo.name, i.fill);
                let [x, y] = *demo.anchors.get(&i.fill).ok_or_else(missing)?;
                Ok(ArtFill {
                    fill: Fill::clone(desc.fills.get(&i.fill).ok_or_else(missing)?),
                    anchor: [x + f64::from(i.dx), y + f64::from(i.dy)],
                    color: i.color,
                    opacity: i.opacity,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Art { fills })
    }
}

/// What a unit's blocks draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The surface, W × H.
    pub size: SurfaceSize,
    /// The picture its parts are made of.
    pub art: Art,
    /// Whether hills stand for the layers.
    pub hills: bool,
}

/// The `bench` unit whose loaded scene is the picture. Its strokes are
/// outlined for a home view of 10.24 px a unit; the largest scale here is
/// 6.48, layer 5's at 3840 × 2160.
const TIGER_UNIT: &str = "tiger-2048x2048";

/// The scene of the unit `unit`. An error without the Tiger's file, as
/// `bench`'s units.
pub fn game_scene(unit: &str) -> Result<Scene, String> {
    let (size, hills) = game_unit(unit).ok_or_else(|| format!("no game unit {unit:?}"))?;
    let art = Art::of(&load_unit(TIGER_UNIT)?.demo)?;
    Ok(Scene { size, art, hills })
}

// --------------------------------------------------------------- the frames

/// The counts of a block's last frame, read outside the timed span: the
/// block's items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameCounts {
    /// The distinct fills with an instance whose bound's box meets the
    /// surface.
    ///
    /// READING: section 6 gives `fills_in_view` beside `instances`, and
    /// "910 layer rasters in about 4,000 instances": a raster counts once,
    /// an instance is not culled for being out of view.
    pub fills_in_view: u64,
    /// The frame's instances.
    pub instances: u64,
    /// Σ `PlacedBounds::pieces` of the frame's new rasters.
    pub pieces_bound: u64,
    /// `key_log()`'s candidates.
    pub candidates: u64,
    /// `keys_skipped()`.
    pub keys_skipped: u64,
    /// `flush_log()`'s chains, the frame's early flushes' included.
    pub chains: u64,
    /// The rasters held after the frame's releases.
    pub rasters_held: u64,
    /// Σ `Intermediates::bytes` over them.
    pub raster_bytes: u64,
    /// The most raster sets a layer holds, one a phase.
    pub phases_held: u64,
}

/// Every path flattened and uploaded, once a level.
#[derive(Default)]
struct Paths {
    /// The flattened paths, for the check's `simd`.
    flats: Vec<FlatPath>,
    /// Each one's id in the renderer and its figures.
    uploads: Vec<(FlatId, FlatFigures)>,
}

impl Paths {
    /// The index of `path`, flattened at `level` and uploaded to `r`.
    fn add(
        &mut self,
        r: &mut MetalRenderer,
        path: &Path,
        rule: FillRule,
        level: f64,
    ) -> Result<usize, Error> {
        let flat = flatten(path, rule, level)?;
        let figures = validate_flat(&flat)?;
        self.uploads.push((r.upload_flat(&flat)?, figures));
        self.flats.push(flat);
        Ok(self.flats.len() - 1)
    }
}

/// A fill of a [`Part`].
struct PartFill {
    /// Its path, an index of [`Paths`].
    path: usize,
    /// What the path's points are relative to, units.
    anchor: [f64; 2],
    color: Color,
    opacity: u8,
}

/// The fills of a part of the scene, in paint order, and its scale.
struct Part {
    /// Pixels a unit.
    scale: f64,
    fills: Vec<PartFill>,
}

impl Part {
    /// One opaque fill in pixels: the sky, or a hill.
    fn opaque(
        r: &mut MetalRenderer,
        paths: &mut Paths,
        path: &Path,
        color: Color,
    ) -> Result<Part, Error> {
        Ok(Part {
            scale: 1.0,
            fills: vec![PartFill {
                path: paths.add(r, path, FillRule::NonZero, level(1.0))?,
                anchor: [0.0; 2],
                color,
                opacity: 255,
            }],
        })
    }

    /// The fills `of` a picture at `scale`; `seen` holds the pictures'
    /// paths so far by fill and level.
    fn art(
        r: &mut MetalRenderer,
        (paths, seen): (&mut Paths, &mut BTreeMap<(usize, u64), usize>),
        art: &Art,
        of: impl Iterator<Item = usize>,
        scale: f64,
    ) -> Result<Part, Error> {
        let level = level(scale);
        let fills = of
            .map(|i| {
                let a = &art.fills[i];
                let path = match seen.get(&(i, level.to_bits())) {
                    Some(&path) => path,
                    None => {
                        let path = paths.add(r, &a.fill.path, a.fill.rule, level)?;
                        seen.insert((i, level.to_bits()), path);
                        path
                    }
                };
                Ok(PartFill {
                    path,
                    anchor: a.anchor,
                    color: a.color,
                    opacity: a.opacity,
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Part { scale, fills })
    }

    /// The part's fills to make, turned by `angle`, its corner at `at`:
    /// pushed onto `out`.
    fn make(&self, angle: f64, at: [f64; 2], out: &mut Vec<Make>) {
        let (sin, cos) = angle.sin_cos();
        let s = self.scale;
        let m = Transform::new(s * cos, s * -sin, s * sin, s * cos);
        out.extend(self.fills.iter().map(|fill| {
            let [x, y] = fill.anchor;
            Make {
                path: fill.path,
                m,
                t: [m.m00 * x + m.m01 * y + at[0], m.m10 * x + m.m11 * y + at[1]],
            }
        }));
    }
}

/// A raster to make: a path, and `place`'s M and t.
#[derive(Clone, Copy)]
struct Make {
    path: usize,
    m: Transform,
    t: [f64; 2],
}

/// Rasters made together by one `rasterize_placed_all`, in its order.
#[derive(Default)]
struct Batch {
    makes: Vec<Make>,
    placed: Vec<(FlatId, Placed)>,
    bounds: Vec<PlacedBounds>,
    ids: Vec<RasterId>,
}

impl Batch {
    /// Places [`Self::makes`], in place of what was placed before.
    fn place(&mut self, paths: &Paths) -> Result<(), String> {
        self.placed.clear();
        self.bounds.clear();
        for (k, make) in self.makes.iter().enumerate() {
            let (id, figures) = &paths.uploads[make.path];
            let (placed, bounds) = place_figures(figures, make.m, make.t)
                .and_then(|p| Ok((p, validate_placed(figures, &p)?)))
                .map_err(|e| format!("placing fill {k} of a batch: {e:?}"))?;
            self.placed.push((*id, placed));
            self.bounds.push(bounds);
        }
        Ok(())
    }

    /// Queues what was placed.
    fn rasterize(&mut self, r: &mut MetalRenderer) -> Result<(), String> {
        self.ids = r
            .rasterize_placed_all(&self.placed)
            .map_err(|e| format!("rasterize: {e:?}"))?;
        Ok(())
    }
}

/// `x` as whole pixels and the fraction past them, 0 or more: where an
/// instance goes, and where its raster is placed.
fn split(x: f64) -> (i32, f64) {
    let whole = x.floor();
    (whole as i32, x - whole)
}

/// The parts of a scene that the camera moves: the layers, then the
/// playfield.
const SCROLLED: usize = LAYERS + 1;

/// The parts of a [`Scene`], back to front.
struct Parts {
    sky: Part,
    /// The layers, or the hills in their place.
    layers: Vec<Part>,
    playfield: Part,
    character: Part,
}

impl Parts {
    /// The parts of `scene`, their paths flattened and uploaded.
    fn new(r: &mut MetalRenderer, paths: &mut Paths, scene: &Scene) -> Result<Parts, Error> {
        let (size, art) = (scene.size, &scene.art);
        let h = f64::from(size.height);
        let sky = Part::opaque(r, paths, &sky_path(size), SKY)?;
        let mut seen = BTreeMap::new();
        let mut layers = Vec::with_capacity(LAYERS);
        for k in 1..=LAYERS {
            layers.push(if scene.hills {
                Part::opaque(r, paths, &hill_path(k, size), GREENS[k - 1])?
            } else {
                let scale = layer_height(k, size) / ART;
                Part::art(r, (paths, &mut seen), art, 0..ART_FILLS, scale)?
            });
        }
        let played = (0..PLAYED).map(|n| 9 * n);
        let scale = PLAYFIELD_HEIGHT * h / ART;
        let playfield = Part::art(r, (paths, &mut seen), art, played, scale)?;
        // A character is 200 s high, so its scale is s.
        let even = (0..ART_FILLS).step_by(2);
        let character = Part::art(r, (paths, &mut seen), art, even, h / 1080.0)?;
        Ok(Parts {
            sky,
            layers,
            playfield,
            character,
        })
    }

    /// Scrolled part `p`, below [`SCROLLED`]: layer p + 1, or after the
    /// layers the playfield.
    fn scrolled_part(&self, p: usize) -> &Part {
        self.layers.get(p).unwrap_or(&self.playfield)
    }

    /// The fills of the scrolled parts.
    fn scrolled(&self) -> usize {
        (0..SCROLLED)
            .map(|p| self.scrolled_part(p).fills.len())
            .sum()
    }
}

/// A block's renderer, paths, rasters and frame number.
pub struct GameFrames {
    policy: Policy,
    size: SurfaceSize,
    hills: bool,
    tile: TileSize,
    r: MetalRenderer,
    paths: Paths,
    parts: Parts,
    /// The fractions of a pixel at which the rasters made at set-up stand,
    /// of each scrolled part (`Parts::scrolled_part`): one with `whole` and
    /// `snap`, those it comes to with `phase`, none with `remade`.
    sets: Vec<Vec<f64>>,
    /// The rasters made at set-up, held from then on: the sky's, then of
    /// each scrolled part a set for each of its `sets`.
    still: Batch,
    /// The rasters the last frame made: with `remade` the layers' and the
    /// playfield's, held until the next frame's render; then the
    /// characters', released after their own.
    moving: Batch,
    /// How many of `moving` a frame leaves held, its first.
    kept: usize,
    /// The next frame's number.
    next: u64,
    /// The last frame, its rasters named.
    frame: Frame,
    /// The last frame's render, dropped before the next.
    last: Option<InPlace>,
    /// The pool's compactions so far: after the set-up, then after each
    /// frame.
    compactions: Vec<u32>,
}

impl GameFrames {
    /// The state before frame 0 of `scene` under `policy`.
    pub fn new(policy: Policy, scene: &Scene, tile: TileSize) -> Result<GameFrames, String> {
        if scene.art.fills.len() != ART_FILLS {
            let n = scene.art.fills.len();
            return Err(format!("a picture of {n} fills, not {ART_FILLS}"));
        }
        let mut r = metal("game")?;
        r.set_probe(false)?;
        let mut paths = Paths::default();
        let parts = Parts::new(&mut r, &mut paths, scene).map_err(|e| format!("a path: {e:?}"))?;
        let kept = match policy {
            Policy::Whole | Policy::Snap | Policy::Phase => 0,
            Policy::Remade => parts.scrolled(),
        };
        let sets = match policy {
            Policy::Whole | Policy::Snap => vec![vec![0.0]; SCROLLED],
            Policy::Phase => (1..=LAYERS)
                .map(layer_phases)
                .chain([playfield_phases()])
                .collect(),
            Policy::Remade => vec![Vec::new(); SCROLLED],
        };
        let mut w = GameFrames {
            policy,
            size: scene.size,
            hills: scene.hills,
            tile,
            r,
            paths,
            parts,
            sets,
            still: Batch::default(),
            moving: Batch::default(),
            kept,
            next: 0,
            frame: Frame::new(scene.size, Color::WHITE),
            last: None,
            compactions: Vec::new(),
        };
        let mut still = Batch::default();
        w.parts.sky.make(0.0, [0.0; 2], &mut still.makes);
        for (p, set) in w.sets.iter().enumerate() {
            for &fraction in set {
                w.make_scrolled(p, fraction, &mut still.makes);
            }
        }
        still.place(&w.paths)?;
        still.rasterize(&mut w.r)?;
        w.still = still;
        // So that no frame's flush holds them.
        w.r.flush();
        w.r.take_flush_times();
        w.compactions.push(w.r.pool_log().compactions);
        Ok(w)
    }

    /// The left edge of layer `k`, or of the hill in its place.
    fn layer_x(&self, k: usize, camera: f64) -> f64 {
        if self.hills {
            hill_x(k, camera)
        } else {
            layer_x(k, self.size, camera)
        }
    }

    /// The fraction of a pixel scrolled part `p` stands at with the camera
    /// at `camera`: its offset's, which is to the left, not the camera's.
    fn fraction(&self, p: usize, camera: f64) -> f64 {
        let x = if p < LAYERS {
            self.layer_x(p + 1, camera)
        } else {
            // The columns are whole pixels apart: one fraction serves them all.
            playfield_at(0, self.size, camera)[0]
        };
        split(x).1
    }

    /// The fills of scrolled part `p` to make at `fraction` of a pixel,
    /// pushed onto `out`.
    fn make_scrolled(&self, p: usize, fraction: f64, out: &mut Vec<Make>) {
        let y = if p < LAYERS && !self.hills {
            f64::from(self.size.height) - layer_height(p + 1, self.size)
        } else {
            0.0
        };
        self.parts.scrolled_part(p).make(0.0, [fraction, y], out);
    }

    /// The set-up's rasters a frame with the camera at `camera` draws, in
    /// paint order: the sky's, and of each scrolled part made there one set:
    /// with `phase` the one at the part's fraction.
    fn still_ids(&self, camera: f64) -> Result<Vec<RasterId>, String> {
        let mut at = self.parts.sky.fills.len();
        let mut out = self.still.ids[..at].to_vec();
        for (p, set) in self.sets.iter().enumerate() {
            if set.is_empty() {
                continue;
            }
            let n = if self.policy == Policy::Phase {
                let x = self.fraction(p, camera);
                set.iter()
                    .position(|&s| s == x)
                    .ok_or_else(|| format!("scrolled part {p}: no raster set at {x} px"))?
            } else {
                0
            };
            let fills = self.parts.scrolled_part(p).fills.len();
            out.extend(&self.still.ids[at + n * fills..][..fills]);
            at += set.len() * fills;
        }
        Ok(out)
    }

    /// The characters' fills of frame `f` to make, pushed onto `out`.
    fn turn(&self, f: u64, out: &mut Vec<Make>) {
        let part = &self.parts.character;
        // The picture's centre is half its side from its corner.
        let half = ART / 2.0 * part.scale;
        for c in 0..CHARACTERS {
            let angle = character_angle(c, f);
            let (sin, cos) = angle.sin_cos();
            let [x, y] = character_centre(c, self.size);
            let corner = [x - half * (cos - sin), y - half * (sin + cos)];
            part.make(angle, corner, out);
        }
    }

    /// The instances with the camera at `camera`, from the rasters
    /// [`Self::still_ids`] names and `moving`'s, which together are the
    /// parts' in paint order.
    fn compose(&mut self, camera: f64) -> Result<(), String> {
        let mut ids = self.still_ids(camera)?;
        ids.extend(&self.moving.ids);
        // An offset's whole pixels: the raster stands at its fraction, except
        // with `snap`, whose one set stands at 0.
        let pixel: fn(f64) -> i32 = match self.policy {
            Policy::Snap => snapped,
            _ => |x| split(x).0,
        };
        let clip = Rect::of_surface(self.size);
        let out = &mut self.frame.instances;
        out.clear();
        let mut put = |fill: &PartFill, raster: RasterId, dx: i32, dy: i32| {
            out.push(Instance {
                raster,
                dx,
                dy,
                color: fill.color,
                opacity: fill.opacity,
                clip,
                group: 0,
            });
        };
        let parts = &self.parts;
        let mut rest = &ids[..];
        let mut next = |part: &Part| {
            let (now, after) = rest.split_at(part.fills.len());
            rest = after;
            now
        };
        for (fill, &id) in parts.sky.fills.iter().zip(next(&parts.sky)) {
            put(fill, id, 0, 0);
        }
        for (k, layer) in (1..).zip(&parts.layers) {
            let ids = next(layer);
            let copies = if self.hills {
                vec![hill_x(k, camera)]
            } else {
                layer_copies(k, self.size, camera)
            };
            for x in copies {
                let dx = pixel(x);
                for (fill, &id) in layer.fills.iter().zip(ids) {
                    put(fill, id, dx, 0);
                }
            }
        }
        let ids = next(&parts.playfield);
        for i in 0..PLAYFIELD {
            let [x, y] = playfield_at(i, self.size, camera);
            let n = i % PLAYED;
            put(&parts.playfield.fills[n], ids[n], pixel(x), y as i32);
        }
        for _ in 0..CHARACTERS {
            let ids = next(&parts.character);
            for (fill, &id) in parts.character.fills.iter().zip(ids) {
                put(fill, id, 0, 0);
            }
        }
        Ok(())
    }

    /// The last frame, its rasters named.
    pub fn drawn(&self) -> &Frame {
        &self.frame
    }

    /// The last frame's pixels, `Target::as_bytes`' layout; empty before
    /// the first.
    pub fn pixels(&self) -> Vec<u8> {
        self.last.as_ref().map(InPlace::pixels).unwrap_or_default()
    }

    /// The block's renderer.
    pub fn metal(&mut self) -> &mut MetalRenderer {
        &mut self.r
    }

    /// The rasters a frame leaves held.
    fn held(&self) -> impl Iterator<Item = RasterId> {
        let moving = &self.moving.ids[..self.kept.min(self.moving.ids.len())];
        self.still.ids.iter().chain(moving).copied()
    }

    /// The last frame's counts.
    pub fn counts(&mut self) -> Result<GameCounts, String> {
        // Read before the flush below, which begins another log.
        let chains = u64::from(self.r.flush_log().chains);
        let candidates = self.r.key_log().candidates;
        let keys_skipped = self.r.keys_skipped();
        // Makes the rasters' sizes exact.
        self.r.flush();
        let raster_bytes = self
            .held()
            .map(|id| Intermediates::bytes(&self.r, id).map(|b| b.bytes))
            .sum::<Result<u64, Error>>()
            .map_err(|e| format!("a held raster: {e:?}"))?;

        let bounds: BTreeMap<RasterId, &PlacedBounds> = [&self.still, &self.moving]
            .into_iter()
            .flat_map(|b| b.ids.iter().copied().zip(&b.bounds))
            .collect();
        let (w, h) = (self.size.width as i32, self.size.height as i32);
        let in_view: BTreeSet<RasterId> = self
            .frame
            .instances
            .iter()
            .filter(|i| {
                let b = bounds[&i.raster];
                let (x, y) = (b.column0 + i.dx, b.row0 + i.dy);
                x < w && x + b.columns as i32 > 0 && y < h && y + b.rows as i32 > 0
            })
            .map(|i| i.raster)
            .collect();
        Ok(GameCounts {
            fills_in_view: in_view.len() as u64,
            instances: self.frame.instances.len() as u64,
            pieces_bound: self.moving.bounds.iter().map(|b| b.pieces).sum(),
            candidates,
            keys_skipped,
            chains,
            rasters_held: self.held().count() as u64,
            raster_bytes,
            // `remade` holds the one set its frame placed, in `moving`.
            phases_held: self.sets[..LAYERS].iter().map(Vec::len).fold(1, usize::max) as u64,
        })
    }

    /// The last frame as `simd` draws it: each raster from the same
    /// flattened path by `place` and `transform_flat`, the same instances.
    fn simd_pixels(&self) -> Result<Vec<u8>, String> {
        let fail = |e: Error| format!("simd: {e:?}");
        let mut simd = SimdRenderer::new();
        let named: BTreeSet<RasterId> = self.frame.instances.iter().map(|i| i.raster).collect();
        let mut of = BTreeMap::new();
        for batch in [&self.still, &self.moving] {
            let made = batch.ids.iter().zip(&batch.makes);
            for (&id, make) in made.filter(|(id, _)| named.contains(id)) {
                let flat = &self.paths.flats[make.path];
                let placed = place(flat, make.m, make.t).map_err(fail)?;
                let raster = simd
                    .rasterize(&transform_flat(flat, &placed))
                    .map_err(fail)?;
                of.insert(id, raster);
            }
        }
        let mut frame = self.frame.clone();
        for i in &mut frame.instances {
            i.raster = of[&i.raster];
        }
        let mut target = Target::new(self.size);
        simd.render(&frame, self.tile, &mut target).map_err(fail)?;
        Ok(target.into_bytes())
    }

    /// The pool's compactions during the last `frames` frames.
    fn compactions_in_last(&self, frames: usize) -> u32 {
        let n = self.compactions.len() - 1;
        self.compactions[n] - self.compactions[n - frames.min(n)]
    }
}

/// `setup`: the last frame's token and what the renderer recorded since it
/// dropped, untimed. `frame`: frame f as the module says, timed, f one more
/// each time.
impl Frames for GameFrames {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        self.r.take_render_times();
        self.r.take_flush_times();
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let f = self.next;
        self.next += 1;
        let c0 = profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let camera = camera(self.policy, f);
        let mut moving = std::mem::take(&mut self.moving);
        moving.makes.clear();
        if self.policy == Policy::Remade {
            for p in 0..SCROLLED {
                self.make_scrolled(p, self.fraction(p, camera), &mut moving.makes);
            }
        }
        self.turn(f, &mut moving.makes);
        moving.place(&self.paths)?;
        let prepare = t0.elapsed().as_secs_f64() * 1e6;

        // The last frame's that it left held.
        let mut stale = std::mem::take(&mut moving.ids);
        stale.truncate(self.kept);
        moving.rasterize(&mut self.r)?;
        self.moving = moving;
        self.compose(camera)?;
        let token = self
            .r
            .render_in_place(&self.frame, self.tile, &self.frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        token.wait();
        for &id in stale.iter().chain(&self.moving.ids[self.kept..]) {
            self.r.release(id).map_err(|e| format!("release: {e:?}"))?;
        }
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(token);

        self.compactions.push(self.r.pool_log().compactions);
        let render = plain_measures(&mut self.r);
        let gpu_cb: f64 = render.rows.iter().map(|(_, v)| v).sum();
        let gpu_flush = self
            .r
            .take_flush_times()
            .iter()
            .fold(0.0, |s, e| s + (e.gpu_end - e.gpu_start))
            * 1e6;
        Ok(FrameOut {
            rows: [
                ("frame_wall", wall),
                ("frame_cpu", c1.saturating_sub(c0) as f64 / 1e3),
                ("prepare_wall", prepare),
                ("gpu_flush", gpu_flush),
                ("gpu_frame", gpu_cb + gpu_flush),
            ]
            .map(|(k, v)| (k.to_string(), v))
            .into(),
            gpu: render.gpu,
            traced: None,
        })
    }
}

/// The pixels in which `got` differs from `want`, the frame of `whose`; an
/// error if they are not of one size.
fn differing(got: &[u8], want: &[u8], whose: &str) -> Result<usize, String> {
    if got.len() != want.len() {
        return Err(format!("{} bytes, {whose}'s {}", got.len(), want.len()));
    }
    let pixels = got.chunks(4).zip(want.chunks(4));
    Ok(pixels.filter(|(a, b)| a != b).count())
}

/// Ok if `got` and `want`, the frame of `whose`, are the same bytes, else an
/// error with the number of pixels that differ.
fn same_pixels(got: &[u8], want: &[u8], whose: &str) -> Result<(), String> {
    match differing(got, want, whose)? {
        0 => Ok(()),
        n => Err(format!("differs from {whose} at {n} pixels")),
    }
}

/// The items of `counts`, a value a frame, joined by a comma.
fn count_items(counts: &[GameCounts]) -> Vec<(String, String)> {
    let each = |name: &str, of: fn(&GameCounts) -> u64| {
        let values: Vec<String> = counts.iter().map(|c| of(c).to_string()).collect();
        (name.to_string(), values.join(","))
    };
    vec![
        each("fills_in_view", |c| c.fills_in_view),
        each("instances", |c| c.instances),
        each("pieces_bound", |c| c.pieces_bound),
        each("candidates", |c| c.candidates),
        each("keys_skipped", |c| c.keys_skipped),
        each("chains", |c| c.chains),
        each("rasters_held", |c| c.rasters_held),
        each("raster_bytes", |c| c.raster_bytes),
        each("phases_held", |c| c.phases_held),
    ]
}

/// `block` (named `name` in errors) on `scene` after its check: frames 0
/// and 1 equal to `simd`'s of the same fills (`place`, `transform_flat`),
/// byte for byte, and `phase`'s to `remade`'s too, since `simd` draws a
/// frame's rasters where the frame placed them, right or wrong; its frames,
/// frame 2 next, and its items.
pub fn game_checked(
    block: GameBlock,
    name: &str,
    scene: &Scene,
    tile: TileSize,
) -> Result<(GameFrames, Vec<(String, String)>), String> {
    let fail = |e: String| format!("{name}: {e}");
    let mut w = GameFrames::new(block.policy, scene, tile).map_err(fail)?;
    // The frames that `snap` and `phase` are read against.
    let mut remade = match block.policy {
        Policy::Snap | Policy::Phase => {
            Some(GameFrames::new(Policy::Remade, scene, tile).map_err(fail)?)
        }
        Policy::Whole | Policy::Remade => None,
    };
    let mut counts = Vec::new();
    let mut snap_diff = Vec::new();
    for f in 0..2 {
        let fail = |e: String| format!("{name}: frame {f}: {e}");
        w.setup().map_err(fail)?;
        w.frame().map_err(fail)?;
        let got = w.pixels();
        let want = w.simd_pixels().map_err(fail)?;
        same_pixels(&got, &want, "simd").map_err(fail)?;
        if let Some(r) = &mut remade {
            r.setup().map_err(fail)?;
            r.frame().map_err(fail)?;
            if block.policy == Policy::Phase {
                same_pixels(&got, &r.pixels(), "remade").map_err(fail)?;
            } else {
                let n = differing(&got, &r.pixels(), "remade").map_err(fail)?;
                snap_diff.push(n.to_string());
            }
        }
        counts.push(w.counts().map_err(fail)?);
    }
    let mut pixels =
        "frames 0 and 1 equal to simd from place and transform_flat on the same flattened paths"
            .to_string();
    if block.policy == Policy::Phase {
        pixels += ", and to remade's";
    }
    let mut items = pixels_item(&pixels);
    items.extend(count_items(&counts));
    if block.policy == Policy::Snap {
        items.push(("snap_diff_px".to_string(), snap_diff.join(",")));
    }
    Ok((w, items))
}

/// Runs `block` of the unit `unit` on `scene` after its check, by its
/// [`GameBlock::plan`], and adds the item `compactions` to it.
pub(super) fn game_block(
    h: &mut Host<'_>,
    unit: &str,
    scene: &Scene,
    block: GameBlock,
) -> Result<(), String> {
    let name = block.name(unit);
    let (pace, samples) = block.plan(&h.params);
    let (mut w, items) = game_checked(block, &name, scene, h.tile())?;
    let device = w.metal().device().retain();
    h.block(name, pace, samples, &device, &mut w, items)?;
    let done = h.blocks.last_mut().ok_or("no block after its run")?;
    let compactions = w.compactions_in_last(samples);
    done.items
        .push(("compactions".to_string(), compactions.to_string()));
    Ok(())
}

/// The unit `game:{unit}`: its blocks in the order [`ordered_blocks`] gives
/// for the run's rotation.
///
/// A unit `meadow-...` is the drawn side scroller's ([`meadow`]).
pub(super) fn game_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    if let Some(size) = meadow::meadow_unit(unit) {
        return meadow::meadow_part(h, unit, size);
    }
    let scene = game_scene(unit)?;
    for block in ordered_blocks(game_blocks(), h.params.rotation) {
        game_block(h, unit, &scene, block)?;
    }
    Ok(())
}

pub mod meadow;

#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod tests;
