// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `game` blocks (design/020 section 6), macOS and the feature
//! `app-blocks` only: a side-scrolling scene, `metal` rendering in place,
//! offscreen, driven on `FlatRenderer` directly as `frame-gpuflat-metal` is
//! ([`super::flat_metal`]): each path uploaded once a level (`upload_flat`),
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
//! In a unit `hills-...` five opaque hills ([`hill_path`], [`GREENS`]) stand
//! for the layers, from [`hill_x`].
//!
//! | Policy | Camera's step | Layers and playfield | Rasters a frame makes |
//! |---|---|---|---|
//! | `whole` | 10 px | their rasters made at set-up; instances move | the characters' 728 |
//! | `remade` | 2.5 px | placed at their offset | every fill but the sky |
//!
//! The camera is at step · tri(f), tri the wave 0, 1, ..., 64, 63, ..., 0,
//! ... ([`super::app_text::tri`]), f counting from 0 at the block's first
//! check frame. The characters' rasters are released after their frame;
//! `remade`'s other rasters after the next frame's render, so that after a
//! frame a block holds the sky's, and the layers' and the playfield's that
//! the frame placed. The rasters made at set-up are flushed there, so no
//! frame's flush holds them.
//!
//! READING: a fill is flattened at the smallest power of two at or above
//! ‖M‖_F, √2 times its scale ([`level`]): design/017's level, which section
//! 6 names. Of the power of two at or above the scale alone, `place` refuses
//! layers 4 and 5 and the characters at both sizes (R19b G2).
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
//! **Before timing** ([`game_checked`]), the frames 0 and 1 must equal
//! `simd`'s of the same fills byte for byte; the timed frames, warm-up
//! included, go on from frame 2. Items: `pixels`, then [`GameCounts`]'
//! fields by their names over the two frames, joined by a comma.

#![expect(
    dead_code,
    unused_variables,
    reason = "a8: skeletons; the builder removes this"
)]

use spinext_core::{Color, Fill, Frame, Path, SurfaceSize, TileSize};
use spinext_metal::renderer::MetalRenderer;

use super::app_counts::RatioPair;
use super::host::{FrameOut, Frames, Host};
use crate::demo::frame::DemoScene;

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
    /// Every layer and the playfield placed at its offset and rasterized
    /// each frame.
    Remade,
}

/// One block of a `game` unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameBlock {
    /// The layers' policy.
    pub policy: Policy,
}

impl GameBlock {
    /// The block's name in the unit `unit` (`1920x1080`, ...):
    /// `game/{unit}/{policy}; metal in place; b2b warm`.
    pub fn name(&self, unit: &str) -> String {
        let policy = match self.policy {
            Policy::Whole => "whole",
            Policy::Remade => "remade",
        };
        format!("game/{unit}/{policy}; metal in place; b2b warm")
    }
}

/// The blocks of a `game` unit in the listed order (design/020 section 7; a
/// run with an odd rotation reverses it): section 6's order.
pub fn game_blocks() -> Vec<GameBlock> {
    [Policy::Whole, Policy::Remade]
        .map(|policy| GameBlock { policy })
        .into()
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
    // An empty list, not `todo!`: tests walk `ratio_pairs()`.
    Vec::new()
}

// ---------------------------------------------------------------- the scene

/// The camera's place at frame `f` under `policy`, pixels: its step times
/// tri(f), n = 64.
pub fn camera(policy: Policy, f: u64) -> f64 {
    todo!("a8: the camera")
}

/// The level a fill of the picture at `scale` px a unit is flattened at:
/// the smallest power of two at or above √2 · `scale`, ‖M‖_F of its scaling
/// or of its scaling and rotation.
pub fn level(scale: f64) -> f64 {
    todo!("a8: the level")
}

/// Layer `k` (1 to 5)'s height, pixels.
pub fn layer_height(k: usize, size: SurfaceSize) -> f64 {
    todo!("a8: a layer's height")
}

/// The pixels from a copy of layer `k`'s picture to the next: its height
/// rounded up.
pub fn layer_pitch(k: usize, size: SurfaceSize) -> i32 {
    todo!("a8: a layer's pitch")
}

/// The left edge of layer `k`'s first copy with the camera at `camera`:
/// −⌊0.2 k height⌋ less the layer's share of the camera's way. Exact for a
/// camera on quarters of a pixel whose share is on quarters too.
pub fn layer_x(k: usize, size: SurfaceSize, camera: f64) -> f64 {
    todo!("a8: a layer's place")
}

/// The left edges of the copies of layer `k` drawn with the camera at
/// `camera`, left to right: of the row that starts at [`layer_x`], those
/// whose slot, a pitch wide, meets the surface.
pub fn layer_copies(k: usize, size: SurfaceSize, camera: f64) -> Vec<f64> {
    todo!("a8: a layer's copies")
}

/// Where the playfield's instance `i` puts the picture's corner with the
/// camera at `camera`: ((i mod 50)⌊W/50⌋ less the camera, modulo W;
/// ⌊i/50⌋⌊H/10⌋).
pub fn playfield_at(i: usize, size: SurfaceSize, camera: f64) -> [f64; 2] {
    todo!("a8: the playfield")
}

/// The centre of character `c` (0 to 7): ((c + 0.5) W/8, 0.75 H).
pub fn character_centre(c: usize, size: SurfaceSize) -> [f64; 2] {
    todo!("a8: a character's centre")
}

/// The angle character `c` is turned by at frame `f`, radians, from the x
/// axis towards the y axis: 0.2 sin(2π(f + 2c)/16).
pub fn character_angle(c: usize, f: u64) -> f64 {
    todo!("a8: a character's angle")
}

/// Hill `k`'s left edge with the camera at `camera`: the layer's share of
/// the camera's way to the left.
///
/// READING: a hill starts at 0; the layers' starts are of their pictures.
pub fn hill_x(k: usize, camera: f64) -> f64 {
    todo!("a8: a hill's place")
}

/// Hill `k`'s outline: from x = 0 to 2 W every 16 px, y = H (b − 0.08
/// (sin(2πx/λ) + 0.5 sin(5.4πx/λ))), closed along the surface's bottom edge.
pub fn hill_path(k: usize, size: SurfaceSize) -> Path {
    todo!("a8: a hill's outline")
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
        todo!("a8: the picture")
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

/// The scene of the unit `unit`. An error without the Tiger's file, as
/// `bench`'s units.
pub fn game_scene(unit: &str) -> Result<Scene, String> {
    todo!("a8: the unit's scene")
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

/// A block's renderer, paths, rasters and frame number.
pub struct GameFrames {
    policy: Policy,
    size: SurfaceSize,
}

impl GameFrames {
    /// The state before frame 0 of `scene` under `policy`.
    pub fn new(policy: Policy, scene: &Scene, tile: TileSize) -> Result<GameFrames, String> {
        todo!("a8: the set-up")
    }

    /// The last frame, its rasters named.
    pub fn drawn(&self) -> &Frame {
        todo!("a8: the last frame")
    }

    /// The last frame's pixels, `Target::as_bytes`' layout; empty before
    /// the first.
    pub fn pixels(&self) -> Vec<u8> {
        todo!("a8: the target's pixels")
    }

    /// The block's renderer.
    pub fn metal(&mut self) -> &mut MetalRenderer {
        todo!("a8: the renderer")
    }

    /// The last frame's counts.
    pub fn counts(&mut self) -> Result<GameCounts, String> {
        todo!("a8: the counts")
    }
}

/// `setup`: the last frame's token and what the renderer recorded since it
/// dropped, untimed. `frame`: frame f as the module says, timed, f one more
/// each time.
impl Frames for GameFrames {
    fn setup(&mut self) -> Result<(), String> {
        todo!("a8: before a frame")
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        todo!("a8: a frame")
    }
}

/// `block` (named `name` in errors) on `scene` after its check: frames 0
/// and 1 equal to `simd`'s of the same fills (`place`, `transform_flat`),
/// byte for byte; its frames, frame 2 next, and its items.
pub fn game_checked(
    block: GameBlock,
    name: &str,
    scene: &Scene,
    tile: TileSize,
) -> Result<(GameFrames, Vec<(String, String)>), String> {
    todo!("a8: the check")
}

/// The unit `game:{unit}`: its blocks in the order [`super::ordered_blocks`] gives
/// for the run's rotation, back to back, `b2b_samples` samples each.
pub(super) fn game_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    todo!("a8: the unit")
}

#[cfg(test)]
mod tests;
