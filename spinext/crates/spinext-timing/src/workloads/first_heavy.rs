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
//! their own. On Tiger the chains start early, inside the build: their GPU
//! time is in `heavy_gpu`, and the CPU's encoding of them in
//! `heavy_prepare`.
//!
//! READING: `heavy_prepare` is 0 on `glyph-1280x800`, which prepares and
//! releases nothing: section 5 lists the row for every unit.
//!
//! A heavy frame that releases its predecessor's rasters may leave the
//! raster pool due for a compaction, which the renderer encodes with its
//! next flush: back to back that is the next heavy frame's, and its GPU time
//! is in `heavy_gpu`; in a paced block it is the next light frame's, and is
//! in that frame's `light_gpu`. The item `compactions` counts those of the
//! timed frames.
//!
//! Missed slots: [`LOAD`] alone is longer than a slot of 8.33 ms, so in
//! `warm` and `spin` every heavy frame ends after its slot and the
//! `missed_frames` and `skipped_slots` items are at least about one a cycle.
//! That is expected, and so are a heavy frame's own where it takes longer
//! than the period. The light frames after it start on the grid again.
//!
//! Items: the check's, as its unit's group gives them, then the host's, then
//! `compactions`. On `paris-move-1280x800` `early`, `early_deferred` and
//! `chains` are left out: a move frame flushes nothing, and the renderer's
//! log would still hold an earlier frame's.

use std::time::{Duration, Instant};

use objc2::Message;
use spinext_core::{Frame, Rect, SurfaceSize, TileSize};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_testkit::scene::SceneDesc;

use super::app_counts::RatioPair;
use super::bench::{BenchKind, SecondKind, scripted_views};
use super::bench_blocks::{BenchUnit, load_unit, timed_frame_built};
use super::bench_second::second_check;
use super::gpu_probe::{GpuProbe, GpuTimes, WorkFactor};
use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::{
    check_equal, cpu_bytes, metal, pixels_item, plain_measures, prepared, rasterize_scene,
    with_damage,
};
use super::{
    FIRST_HEAVY_UNITS, TYPING_STEPS, Unit, damage_rects_text, ordered_blocks, ticks_to_seconds,
    typing_steps,
};
use crate::demo::frame::{DemoRenderer, Stage};
use crate::demo::view::View;
use crate::profile;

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
    WARM_AT_LEAST.next_multiple_of(light + 1)
}

/// The timed frames of a paced block of `cycles` cycles ([`CYCLES`] in a
/// run): `cycles` · (`light` + 1).
pub fn timed_frames(light: usize, cycles: usize) -> usize {
    cycles * (light + 1)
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
    match block {
        HeavyBlock::Paced { light, .. } if f % (light as u64 + 1) != light as u64 => Slot::Light,
        HeavyBlock::Paced { .. } | HeavyBlock::B2b => Slot::Heavy,
    }
}

/// The rectangle a light frame of a bench scene damages: the 64 × 64 px at
/// the centre of a surface of `size`, less what falls off it.
pub fn centre(size: SurfaceSize) -> Rect {
    const HALF: i32 = 32;
    let (w, h) = (size.width as i32, size.height as i32);
    Rect::new(
        (w / 2 - HALF).max(0),
        (h / 2 - HALF).max(0),
        (w / 2 + HALF).min(w),
        (h / 2 + HALF).min(h),
    )
}

/// The step of S2's typing recording [`HeavyUnit::Typing`] draws, one of
/// [`TYPING_STEPS`].
const STEP: usize = 15;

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
    TYPING_STEPS
        .iter()
        .zip(typing_steps("glyph")?)
        .find(|(step, _)| **step == STEP)
        .map(|(_, desc)| desc)
        .ok_or_else(|| format!("typing: step {STEP} is not one of {TYPING_STEPS:?}"))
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
    let mut out = Vec::new();
    for u in FIRST_HEAVY_UNITS {
        let Unit::FirstHeavy(unit) = u else { continue };
        let mut rows = vec!["heavy_wall", "heavy_cpu", "heavy_prepare", "heavy_gpu"];
        if heavy_unit(unit) == Some(HeavyUnit::Typing) {
            rows.retain(|r| *r != "heavy_prepare");
        }
        for block in heavy_blocks() {
            let over = match block {
                HeavyBlock::B2b => continue,
                HeavyBlock::Paced {
                    load: Load::None, ..
                } => HeavyBlock::B2b,
                HeavyBlock::Paced {
                    light, period_ns, ..
                } => HeavyBlock::Paced {
                    light,
                    period_ns,
                    load: Load::None,
                },
            };
            out.push(RatioPair {
                num: block.name(unit),
                den: over.name(unit),
                rows: rows.iter().map(|r| r.to_string()).collect(),
            });
        }
    }
    out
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

/// The time now, host seconds.
fn host_seconds() -> Result<f64, String> {
    let tb = profile::timebase().map_err(|e| e.to_string())?;
    let ticks = profile::now_ticks().map_err(|e| e.to_string())?;
    Ok(ticks_to_seconds(tb, ticks))
}

/// `warm`'s load: `probe.run(WorkFactor::Four)`, one after another, until
/// `d` has passed since the call; the last ends at or after it.
pub fn warm_for(probe: &GpuProbe, d: Duration) -> Result<LoadRun, String> {
    let t0 = Instant::now();
    let mut gpu = Vec::new();
    loop {
        gpu.push(probe.run(WorkFactor::Four)?);
        let wall = t0.elapsed();
        if wall >= d {
            return Ok(LoadRun {
                wall_us: wall.as_secs_f64() * 1e6,
                end: host_seconds()?,
                gpu,
            });
        }
    }
}

/// `spin`'s load: the calling thread spins until `d` has passed. It is
/// given nothing of the GPU's, so it submits nothing to it.
pub fn spin_for(d: Duration) -> Result<LoadRun, String> {
    let t0 = Instant::now();
    loop {
        let wall = t0.elapsed();
        if wall >= d {
            return Ok(LoadRun {
                wall_us: wall.as_secs_f64() * 1e6,
                end: host_seconds()?,
                gpu: Vec::new(),
            });
        }
        std::hint::spin_loop();
    }
}

/// What a block draws, loaded once a unit.
#[derive(Clone, Copy)]
pub(super) enum HeavyScene<'a> {
    /// A typing step's scene, its damage the step's.
    Typing(&'a SceneDesc),
    /// A bench scene's frames of a kind.
    Bench(&'a BenchUnit, BenchKind),
}

/// What draws a block's heavy frames.
enum Heavy<'a> {
    /// The typing frame, again each time: the renderer that holds its
    /// rasters.
    Typing(Box<MetalRenderer>),
    /// `bench-second`'s timed frame.
    Bench {
        /// The check's stage, on `metal`.
        stage: Box<Stage>,
        /// Its scene.
        unit: &'a BenchUnit,
        /// The kind's two views.
        views: [View; 2],
        /// The view of the next heavy frame.
        next: usize,
    },
}

/// The metal renderer of a bench block's stage.
fn metal_of(stage: &mut Stage) -> &mut MetalRenderer {
    match stage.renderer() {
        DemoRenderer::Metal(r) => r,
        _ => unreachable!("a bench stage is metal's"),
    }
}

impl Heavy<'_> {
    /// The renderer.
    fn metal(&mut self) -> &mut MetalRenderer {
        match self {
            Heavy::Typing(r) => r,
            Heavy::Bench { stage, .. } => metal_of(stage),
        }
    }
}

/// A block's renderer, scene and frame number.
pub(super) struct HeavyFrames<'a> {
    block: HeavyBlock,
    heavy: Heavy<'a>,
    tile: TileSize,
    /// The last heavy frame's, its rasters held: what a light one draws.
    last: Frame,
    /// What a light frame damages.
    light: Vec<Rect>,
    /// `warm`'s probe, its command queue its own; `None` in another block.
    probe: Option<GpuProbe>,
    /// The next frame's number, for [`slot`].
    next: u64,
    /// What the last frame's slot ran before its frame.
    load: Option<LoadRun>,
    /// The pool's compactions so far: after the check, then after each
    /// frame.
    compactions: Vec<u32>,
}

/// A frame redrawn in place: its times, microseconds.
struct Redrawn {
    wall: f64,
    cpu: f64,
    /// design/019's `gpu_frame`.
    gpu_frame: f64,
    /// The render's GPU start and end.
    gpu: Option<(f64, f64)>,
}

/// `frame` rendered in place over `damage` and waited for.
fn redraw(
    r: &mut MetalRenderer,
    frame: &Frame,
    tile: TileSize,
    damage: &[Rect],
) -> Result<Redrawn, String> {
    let c0 = profile::thread_cpu_ns().unwrap_or(0);
    let t0 = Instant::now();
    let token = r
        .render_in_place(frame, tile, damage)
        .map_err(|e| format!("render: {e:?}"))?;
    token.wait();
    drop(token);
    // The test aid's spin (`--busy-loop`), inside the timed region.
    super::busy::spin("frame", t0);
    let wall = t0.elapsed().as_secs_f64() * 1e6;
    let c1 = profile::thread_cpu_ns().unwrap_or(0);
    let render = plain_measures(r);
    let gpu_cb: f64 = render.rows.iter().map(|(_, v)| v).sum();
    let gpu_flush = r
        .take_flush_times()
        .iter()
        .fold(0.0, |s, e| s + (e.gpu_end - e.gpu_start))
        * 1e6;
    Ok(Redrawn {
        wall,
        cpu: c1.saturating_sub(c0) as f64 / 1e3,
        gpu_frame: gpu_cb + gpu_flush,
        gpu: render.gpu,
    })
}

/// Rows from their names and values.
fn rows<const N: usize>(of: [(&str, f64); N]) -> Vec<(String, f64)> {
    of.map(|(k, v)| (k.to_string(), v)).into()
}

impl HeavyFrames<'_> {
    /// The pixels of the renderer's target, which the last frame left,
    /// `Target::as_bytes`' layout; untimed.
    #[cfg(test)]
    pub(super) fn pixels(&mut self) -> Result<Vec<u8>, String> {
        // A frame of no damage draws nothing; its token reads the target.
        let nothing = Frame::new(self.last.size, spinext_core::Color::default());
        let token = self
            .heavy
            .metal()
            .render_in_place(&nothing, self.tile, &[])
            .map_err(|e| format!("pixels: {e:?}"))?;
        Ok(token.pixels())
    }

    /// The block's renderer.
    pub(super) fn metal(&mut self) -> &mut MetalRenderer {
        self.heavy.metal()
    }

    /// What the last frame's slot ran before its frame; `None` where it ran
    /// nothing.
    #[cfg(test)]
    pub(super) fn load(&self) -> Option<&LoadRun> {
        self.load.as_ref()
    }

    /// The load of the block's heavy slot, run now; `None` for a block
    /// without one.
    fn run_load(&self) -> Result<Option<LoadRun>, String> {
        let load = match self.block {
            HeavyBlock::B2b => Load::None,
            HeavyBlock::Paced { load, .. } => load,
        };
        match load {
            Load::None => Ok(None),
            Load::Warm => {
                let probe = self.probe.as_ref().ok_or("a warm block without a probe")?;
                warm_for(probe, LOAD).map(Some)
            }
            Load::Spin => spin_for(LOAD).map(Some),
        }
    }

    /// The last heavy frame again, over the light damage.
    fn light_frame(&mut self) -> Result<FrameOut, String> {
        let d = redraw(self.heavy.metal(), &self.last, self.tile, &self.light)?;
        Ok(FrameOut {
            rows: rows([("light_wall", d.wall), ("light_gpu", d.gpu_frame)]),
            gpu: d.gpu,
            traced: None,
        })
    }

    /// The next heavy frame, over the whole surface; the light frames after
    /// it draw it again.
    fn heavy_frame(&mut self) -> Result<FrameOut, String> {
        let ([wall, cpu, prepare, gpu_frame], gpu) = match &mut self.heavy {
            Heavy::Typing(r) => {
                let whole = [Rect::of_surface(self.last.size)];
                let d = redraw(r, &self.last, self.tile, &whole)?;
                ([d.wall, d.cpu, 0.0, d.gpu_frame], d.gpu)
            }
            Heavy::Bench {
                stage,
                unit,
                views,
                next,
            } => {
                let view = views[*next];
                *next ^= 1;
                let (out, built) = timed_frame_built(
                    stage,
                    &unit.demo,
                    &view,
                    unit.size,
                    self.tile,
                    (false, false),
                )?;
                self.last = built.frame;
                let row = |name: &str| {
                    out.rows
                        .iter()
                        .find(|(k, _)| k == name)
                        .map(|&(_, v)| v)
                        .ok_or_else(|| format!("no {name} row"))
                };
                let values = [
                    row("frame_wall")?,
                    row("frame_cpu")?,
                    row("prepare_wall")?,
                    row("gpu_frame")?,
                ];
                (values, out.gpu)
            }
        };
        Ok(FrameOut {
            rows: rows([
                ("heavy_wall", wall),
                ("heavy_cpu", cpu),
                ("heavy_prepare", prepare),
                ("heavy_gpu", gpu_frame),
            ]),
            gpu,
            traced: None,
        })
    }

    /// The pool's compactions during the last `frames` frames.
    fn compactions_in_last(&self, frames: usize) -> u32 {
        let n = self.compactions.len() - 1;
        self.compactions[n] - self.compactions[n - frames.min(n)]
    }
}

/// `setup`: what the renderer recorded since the last frame dropped,
/// untimed. `frame`: the next frame, light or heavy by [`slot`], in a heavy
/// slot after the block's load.
impl Frames for HeavyFrames<'_> {
    fn setup(&mut self) -> Result<(), String> {
        let r = self.heavy.metal();
        r.take_render_times();
        r.take_flush_times();
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let part = slot(self.block, self.next);
        self.next += 1;
        self.load = None;
        let out = match part {
            Slot::Light => self.light_frame()?,
            Slot::Heavy => {
                self.load = self.run_load()?;
                let mut out = self.heavy_frame()?;
                if let (Some(_), Some(run)) = (&self.probe, &self.load) {
                    out.rows.extend(rows([("warm_wall", run.wall_us)]));
                }
                out
            }
        };
        let compactions = self.heavy.metal().pool_log().compactions;
        self.compactions.push(compactions);
        Ok(out)
    }
}

/// `block` (named `name` in errors) on `scene` after its check, frame 0
/// next, and its items. The check is `typing`'s (the frame over the whole
/// surface equal to `cpu`'s) or `bench-second`'s ([`second_check`]). A heavy
/// frame is drawn before the first light one, untimed, so that there is a
/// last heavy frame to repeat: the check's own on a typing step, one after
/// it on a bench scene.
pub(super) fn heavy_checked<'a>(
    block: HeavyBlock,
    name: &str,
    scene: HeavyScene<'a>,
    tile: TileSize,
) -> Result<(HeavyFrames<'a>, Vec<(String, String)>), String> {
    let fail = |e: String| format!("{name}: {e}");
    let (mut heavy, last, light, items) = match scene {
        HeavyScene::Typing(desc) => typing_checked(name, desc, tile)?,
        HeavyScene::Bench(unit, kind) => bench_checked(name, unit, kind, tile)?,
    };
    let r = heavy.metal();
    let compactions = vec![r.pool_log().compactions];
    let warm = matches!(
        block,
        HeavyBlock::Paced {
            load: Load::Warm,
            ..
        }
    );
    let probe = warm
        .then(|| GpuProbe::new(r.device()))
        .transpose()
        .map_err(fail)?;
    let frames = HeavyFrames {
        block,
        heavy,
        tile,
        last,
        light,
        probe,
        next: 0,
        load: None,
        compactions,
    };
    Ok((frames, items))
}

/// What a check gives: what draws the heavy frames, the last one's
/// [`Frame`], a light frame's damage and the items.
type Ready<'a> = (Heavy<'a>, Frame, Vec<Rect>, Vec<(String, String)>);

/// [`heavy_checked`] on a typing step.
fn typing_checked<'a>(name: &str, desc: &SceneDesc, tile: TileSize) -> Result<Ready<'a>, String> {
    let fail = |e: String| format!("{name}: {e}");
    let light = desc.frame.damage.clone();
    let whole = with_damage(desc, vec![Rect::of_surface(desc.frame.size)]);
    let cpu = cpu_bytes(&whole, tile).map_err(fail)?;
    let (ids, list) = prepared(&whole).map_err(fail)?;
    let mut r = metal(name)?;
    r.set_probe(false).map_err(fail)?;
    let rasters = rasterize_scene(&mut r, &ids, &list).map_err(fail)?;
    let frame = whole
        .to_frame(&rasters)
        .map_err(|f| fail(format!("no raster for {f:?}")))?;
    let token = r
        .render_in_place(&frame, tile, &frame.damage)
        .map_err(|e| fail(format!("render: {e:?}")))?;
    check_equal(name, &token.pixels(), &cpu)?;
    drop(token);
    let mut items = pixels_item("equal to cpu, over the whole surface");
    items.push((
        "note".to_string(),
        format!(
            "{} instances; a heavy frame is the step over the whole surface, a light one over its \
             damage {}",
            frame.instances.len(),
            damage_rects_text(&light)
        ),
    ));
    Ok((Heavy::Typing(Box::new(r)), frame, light, items))
}

/// [`heavy_checked`] on a bench scene's frames of `kind`.
fn bench_checked<'a>(
    name: &str,
    unit: &'a BenchUnit,
    kind: BenchKind,
    tile: TileSize,
) -> Result<Ready<'a>, String> {
    let fail = |e: String| format!("{name}: {e}");
    let views = scripted_views(kind, unit.home, unit.dims)
        .ok_or_else(|| fail(format!("{}: no second view", kind.name())))?;
    let (mut stage, _, mut items) =
        second_check(name, unit, SecondKind::Bench(kind), &views, tile)?;
    // The check ends on view A: B is this one, A the next.
    let (_, built) = timed_frame_built(
        &mut stage,
        &unit.demo,
        &views[1],
        unit.size,
        tile,
        (false, false),
    )
    .map_err(fail)?;
    let light = vec![centre(unit.size)];
    if kind.is_move() {
        items.retain(|(k, _)| !matches!(k.as_str(), "early" | "early_deferred" | "chains"));
    }
    for (_, v) in items.iter_mut().filter(|(k, _)| k == "note") {
        *v = format!(
            "heavy frames are {} frames of views A and B in turn, a light one the last heavy one \
             again over {}; the check's items are B after A, A after B, and the _A, _B, _A2 items \
             its frames A, B, A; scene file {}; heavy_prepare is the build and the release",
            kind.name(),
            damage_rects_text(&light),
            unit.source
        );
    }
    let heavy = Heavy::Bench {
        stage: Box::new(stage),
        unit,
        views,
        next: 0,
    };
    Ok((heavy, built.frame, light, items))
}

/// Runs a checked block `name` on the host: `b2b` for the parameters'
/// `b2b_samples` frames; a paced one at its own period, warm-up and
/// `cycles` cycles.
pub(super) fn run_heavy(
    h: &mut Host<'_>,
    name: String,
    (mut w, items): (HeavyFrames<'_>, Vec<(String, String)>),
    cycles: usize,
) -> Result<(), String> {
    let (pace, samples) = match w.block {
        HeavyBlock::B2b => (Pace::B2b, h.params.b2b_samples),
        HeavyBlock::Paced {
            light, period_ns, ..
        } => (
            Pace::Paced {
                period_ns,
                warmup: warmup_frames(light),
            },
            timed_frames(light, cycles),
        ),
    };
    let device = w.metal().device().retain();
    h.block(name, pace, samples, &device, &mut w, items)?;
    let block = h.blocks.last_mut().ok_or("no block after its run")?;
    let compactions = w.compactions_in_last(samples);
    block
        .items
        .push(("compactions".to_string(), compactions.to_string()));
    Ok(())
}

/// The unit `first-heavy:{unit}`: its blocks in the order
/// [`ordered_blocks`] gives for the run's rotation. An error without the
/// corpus's Noto Sans or the bench scene's file, as `typing`'s and
/// `bench-second`'s units.
pub(super) fn first_heavy_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let of = heavy_unit(unit).ok_or_else(|| format!("no first-heavy unit {unit:?}"))?;
    let (step, bench);
    let scene = match of {
        HeavyUnit::Typing => {
            step = typing_scene()?;
            HeavyScene::Typing(&step)
        }
        HeavyUnit::Bench(name, kind) => {
            bench = load_unit(name)?;
            HeavyScene::Bench(&bench, kind)
        }
    };
    for block in ordered_blocks(heavy_blocks(), h.params.rotation) {
        let name = block.name(unit);
        let ready = heavy_checked(block, &name, scene, h.tile())?;
        run_heavy(h, name, ready, CYCLES)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
