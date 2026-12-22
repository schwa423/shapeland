// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `first-heavy` blocks (design/020 section 5), macOS and the feature
//! `app-blocks` only: one heavy frame after a run of light ones, `metal`
//! rendering in place, offscreen. A unit ([`super::FIRST_HEAVY_UNITS`])
//! carries its surface size; `--size` does not apply.
//!
//! | Unit | Heavy frame, damage the whole surface | Light frame |
//! |---|---|---|
//! | `glyph-1280x800` | step 15 of S2's typing recording at Glyph ([`super::typing_steps`]), its rasters made at set-up | the same frame over the step's damage |
//! | `paris-move-1280x800` | `bench-second`'s move frame, its two views in turn, rasters kept | the last heavy frame's [`Frame`](spinext_core::Frame) over the 64 × 64 px at the surface's centre |
//! | `tiger-2048x2048` | `bench-second`'s zoom frame, its two views in turn, every raster made | as Paris's |
//!
//! Nine blocks a unit ([`heavy_blocks`]): `b2b`, heavy frames only, back to
//! back; `after {N} light; paced {8.33|16.7} ms` for N of 1, 10 and 30, a
//! cycle of N light frames and one heavy one ([`slot`]), a frame a period;
//! and at N = 30 and 8.33 ms `...; warm` and `...; spin`, whose heavy slot
//! first loads the GPU ([`warm_for`]) or the thread alone ([`spin_for`]) for
//! [`LOAD`]. A paced block's warm-up is [`warmup_frames`] frames and its
//! timed frames [`timed_frames`]; the parameters' `--period-ms`, `--warmup`
//! and `--paced-frames` do not apply. The cycle counts frames, the warm-up's
//! included, and not slots of the grid, so neither a probe slot nor a skipped
//! one shifts it.
//!
//! Rows, microseconds: on a light frame `light_wall`, `light_gpu`; on a
//! heavy one `heavy_wall`, `heavy_cpu` (the measuring thread's),
//! `heavy_prepare` (`bench-second`'s `prepare_wall`: the build and the
//! release) and `heavy_gpu`, and in `warm` `warm_wall`, the load's wall time,
//! which no `heavy_*` row holds. `*_gpu` is design/019's `gpu_frame`: the
//! render's command buffer and the frame's flushes in command buffers of
//! their own.
//!
//! READING: `heavy_prepare` is 0 on `glyph-1280x800`, which prepares and
//! releases nothing: section 5 lists the row for every unit.

#![expect(
    dead_code,
    unused_variables,
    reason = "a7: skeletons; the builder removes this"
)]

use std::time::Duration;

use spinext_core::{Rect, SurfaceSize, TileSize};
use spinext_metal::renderer::MetalRenderer;
use spinext_testkit::scene::SceneDesc;

use super::app_counts::RatioPair;
use super::bench::BenchKind;
use super::bench_blocks::BenchUnit;
use super::gpu_probe::{GpuProbe, GpuTimes};
use super::host::{FrameOut, Frames, Host};

/// How long the heavy slot of a `warm` or `spin` block loads the GPU or
/// the thread before its frame.
pub const LOAD: Duration = Duration::from_millis(10);

/// The heavy frames a paced block times: its cycles after the warm-up.
pub const CYCLES: usize = 31;

/// The fewest warm-up frames of a paced block.
const WARM_AT_LEAST: usize = 30;

/// What the heavy slot of a paced block runs before its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    /// Nothing.
    None,
    /// `warm`: the harness's probe kernel on a queue of its own.
    Warm,
    /// `spin`: the thread spins, no GPU work.
    Spin,
}

/// One block of a `first-heavy` unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeavyBlock {
    /// Heavy frames only, back to back.
    B2b,
    /// Cycles of `light` light frames and a heavy one, a frame every
    /// `period_ns`.
    Paced {
        /// N, the light frames before a heavy one.
        light: usize,
        /// The period, nanoseconds.
        period_ns: u64,
        /// What the heavy slot runs first.
        load: Load,
    },
}

impl HeavyBlock {
    /// The block's name in the unit `unit` (`glyph-1280x800`, ...):
    /// `first-heavy/{unit}/b2b`, or `first-heavy/{unit}/after {N} light;
    /// paced {8.33|16.7} ms`, then `; warm` or `; spin`.
    pub fn name(&self, unit: &str) -> String {
        match *self {
            HeavyBlock::B2b => format!("first-heavy/{unit}/b2b"),
            HeavyBlock::Paced {
                light,
                period_ns,
                load,
            } => {
                let ms = period_ns as f64 / 1e6;
                let decimals = if ms < 10.0 { 2 } else { 1 };
                let load = match load {
                    Load::None => "",
                    Load::Warm => "; warm",
                    Load::Spin => "; spin",
                };
                format!("first-heavy/{unit}/after {light} light; paced {ms:.decimals$} ms{load}")
            }
        }
    }
}

/// The blocks of a `first-heavy` unit in the listed order (design/020
/// section 7; a run with an odd rotation reverses it).
///
/// READING: section 5's order: `b2b`; N of 1, 10, 30, each at 8.33 and then
/// 16.7 ms; `warm`, `spin`.
pub fn heavy_blocks() -> Vec<HeavyBlock> {
    const SHORT: u64 = 8_333_333;
    let paced = |light, period_ns, load| HeavyBlock::Paced {
        light,
        period_ns,
        load,
    };
    let mut out = vec![HeavyBlock::B2b];
    for light in [1, 10, 30] {
        out.extend([SHORT, 16_666_667].map(|p| paced(light, p, Load::None)));
    }
    out.extend([Load::Warm, Load::Spin].map(|load| paced(30, SHORT, load)));
    out
}

/// The warm-up of a paced block of cycles of `light` light frames and a
/// heavy one, in frames: the smallest multiple of `light + 1` that is at
/// least 30.
pub fn warmup_frames(light: usize) -> usize {
    todo!("a7: the warm-up")
}

/// The timed frames of a paced block of `cycles` cycles ([`CYCLES`] in a
/// run): `cycles` · (`light` + 1).
pub fn timed_frames(light: usize, cycles: usize) -> usize {
    todo!("a7: the timed frames")
}

/// A frame's part in its cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// A light frame.
    Light,
    /// The heavy one.
    Heavy,
}

/// The part of a block's frame `f`, counted from 0 at the first warm-up
/// frame: in `b2b` every frame is heavy; in a paced block the last of each
/// `light + 1` is.
///
/// READING: heavy last, as "one heavy frame after a run of light ones" and
/// "a cycle of N light frames and one heavy one".
pub fn slot(block: HeavyBlock, f: u64) -> Slot {
    todo!("a7: a frame's part")
}

/// The rectangle a light frame of a bench scene damages: the 64 × 64 px at
/// the centre of a surface of `size`, less what falls off it.
pub fn centre(size: SurfaceSize) -> Rect {
    todo!("a7: the centre")
}

/// Where a `first-heavy` unit's frames come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeavyUnit {
    /// Step 15 of S2's typing recording at Glyph.
    Typing,
    /// The frame of a kind of a `bench-second` unit, by its name.
    Bench(&'static str, BenchKind),
}

/// The unit `unit` (a name of [`super::FIRST_HEAVY_UNITS`] after
/// `first-heavy:`); `None` for another.
pub fn heavy_unit(unit: &str) -> Option<HeavyUnit> {
    match unit {
        "glyph-1280x800" => Some(HeavyUnit::Typing),
        "tiger-2048x2048" => Some(HeavyUnit::Bench("tiger-2048x2048", BenchKind::Zoom)),
        "paris-move-1280x800" => Some(HeavyUnit::Bench("paris-1280x800", BenchKind::Move)),
        _ => None,
    }
}

/// The scene of [`HeavyUnit::Typing`]: step 15 of the recording, its damage
/// the step's. An error without the corpus's Noto Sans.
pub fn typing_scene() -> Result<SceneDesc, String> {
    todo!("a7: the typing step")
}

/// Section 7's pairs of the `first-heavy` blocks, for each unit: each paced
/// block without a load over `b2b`, then `warm` and `spin` each over the
/// paced block they repeat; on `heavy_wall`, `heavy_cpu`, `heavy_prepare`
/// and `heavy_gpu`.
///
/// READING: "paced `heavy_*` over b2b; `warm` and `spin` over paced": the
/// two are not also taken over `b2b`. `glyph` has no `heavy_prepare` pair:
/// the row is 0 there on both sides.
pub fn heavy_pairs() -> Vec<RatioPair> {
    Vec::new()
}

/// What a heavy slot's load did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadRun {
    /// Its wall time, microseconds.
    pub wall_us: f64,
    /// When it ended, in host seconds, the clock of the GPU's times.
    pub end: f64,
    /// The GPU start and end of each command buffer it submitted, in order.
    pub gpu: Vec<GpuTimes>,
}

/// `warm`'s load: `probe.run(WorkFactor::Four)`, one after another, until
/// `d` has passed since the call; the last ends at or after it.
pub fn warm_for(probe: &GpuProbe, d: Duration) -> Result<LoadRun, String> {
    todo!("a7: the GPU's load")
}

/// `spin`'s load: the calling thread spins until `d` has passed. It is
/// given nothing of the GPU's, so it submits nothing to it.
pub fn spin_for(d: Duration) -> Result<LoadRun, String> {
    todo!("a7: the thread's load")
}

/// What a block draws, loaded once a unit.
#[derive(Clone, Copy)]
pub(super) enum HeavyScene<'a> {
    /// A typing step's scene, its damage the step's.
    Typing(&'a SceneDesc),
    /// A bench scene's frames of a kind.
    Bench(&'a BenchUnit, BenchKind),
}

/// A block's renderer, scene and frame number.
///
/// Besides these fields it needs the last heavy frame's [`Frame`](spinext_core::Frame), which a
/// bench scene's light frame draws again: `second_check` and
/// `timed_frame_as` do not give theirs back.
pub(super) struct HeavyFrames<'a> {
    block: HeavyBlock,
    scene: HeavyScene<'a>,
}

impl HeavyFrames<'_> {
    /// The pixels of the renderer's target, which the last frame left,
    /// `Target::as_bytes`' layout; untimed.
    pub(super) fn pixels(&mut self) -> Result<Vec<u8>, String> {
        todo!("a7: the target's pixels")
    }

    /// The block's renderer.
    pub(super) fn metal(&mut self) -> &mut MetalRenderer {
        todo!("a7: the renderer")
    }

    /// What the last frame's slot ran before its frame; `None` where it ran
    /// nothing.
    #[cfg(test)]
    pub(super) fn load(&self) -> Option<&LoadRun> {
        todo!("a7: the last load")
    }
}

/// `setup`: what the renderer recorded since the last frame dropped,
/// untimed. `frame`: the next frame, light or heavy by [`slot`], in a heavy
/// slot after the block's load.
impl Frames for HeavyFrames<'_> {
    fn setup(&mut self) -> Result<(), String> {
        todo!("a7: the set-up")
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        todo!("a7: a frame")
    }
}

/// `block` (named `name` in errors) on `scene` after its check, frame 0
/// next, and its items. The check is `typing`'s (the frame over the whole
/// surface equal to `cpu`'s) or `bench-second`'s ([`second_check`](super::bench_second::second_check)). A heavy
/// frame is drawn before the first light one, untimed, so that there is a
/// last heavy frame to repeat.
pub(super) fn heavy_checked<'a>(
    block: HeavyBlock,
    name: &str,
    scene: HeavyScene<'a>,
    tile: TileSize,
) -> Result<(HeavyFrames<'a>, Vec<(String, String)>), String> {
    todo!("a7: the check")
}

/// Runs a checked block `name` on the host: `b2b` for the parameters'
/// `b2b_samples` frames; a paced one at its own period, warm-up and
/// `cycles` cycles.
pub(super) fn run_heavy(
    h: &mut Host<'_>,
    name: String,
    (w, items): (HeavyFrames<'_>, Vec<(String, String)>),
    cycles: usize,
) -> Result<(), String> {
    todo!("a7: the host's block")
}

/// The unit `first-heavy:{unit}`: its blocks in the order
/// [`ordered_blocks`](super::ordered_blocks)
/// gives for the run's rotation. An error without the corpus's Noto Sans or
/// the bench scene's file, as `typing`'s and `bench-second`'s units.
pub(super) fn first_heavy_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    todo!("a7: the unit")
}

#[cfg(test)]
mod tests;
