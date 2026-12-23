// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `shared-levels` blocks' stages, set-up, check and timed frames
//! (macOS), as `bench_second.rs` and `crossing.rs` have theirs.
//!
//! Before timing, a new `metal` stage draws views A, B and A again, each
//! frame equal byte for byte to the one a new `simd` stage draws in the
//! same order, for both scenes, and its [`SharedCounts`] equal to that
//! frame's; both stages are [`shared_stage`]'s, of the group's one
//! setting, which the counts show. For a kind with a set-up, the check's stage
//! then rehearses the timed frame ([`shared_rehearsal`]). Then a
//! `flush()`; the renderer's `bound_overflows` is 0, else the block is an
//! error. The timed frames are drawn on the check's stage:
//! `bench_blocks::bench_time`'s alternation for `zoom`, else
//! [`SharedFrames`].
//!
//! Items: those of the `bench-second` block of the same views, by the
//! same names and in the same order (`out-seen`'s are a crossing kind's),
//! then of each frame of the check, `_A`, `_B` and `_A2`, and of the
//! rehearsed timed frame, `_T`, where there is one: all the
//! `flats_shared_*`, then all the `flats_cap_retired_*`
//! ([`SharedCounts`]); then `frame_fnv_A`, `frame_fnv_B` and
//! `frame_fnv_A2`, the FNV-1a hash of each check frame's bytes, 16 hex
//! digits, which two builds are compared by.

use objc2::Message;
use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::{FlushLog, Hooks, KeyLog};
use spinext_testkit::hash::fnv1a64;

use super::super::bench_blocks::{BenchUnit, Checked, bench_time, draw, load_unit, timed_frame};
use super::super::bench_second::{FRAMES, second_items, steady_items};
use super::super::crossing::draw_one;
use super::super::host::{FrameOut, Frames, Host, Pace};
use super::{SHARED_LEVELS_CAP, SharedKind, shared_levels_block, shared_views};
use crate::demo::frame::{Built, DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage};
use crate::demo::view::{RendererKind, View};

/// What one frame of a stage of the group did and left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharedCounts {
    /// The frame's `Stage::second`.
    pub second: SecondBuilt,
    /// The shared flats held after it (`Stage::flats_shared`).
    pub shared: usize,
    /// The shared flats it retired because they were over the cap: of
    /// [`SecondBuilt::flats_released`], those that were not of a level
    /// the frame left.
    pub cap_retired: usize,
}

impl SharedCounts {
    /// What the last frame of `stage` did and left, from the counts
    /// `before` it: `None` after a clear or on a new stage. A frame at
    /// another level releases every flat of the level left, levels kept
    /// being 1; the rest of its releases are the cap's.
    fn after(stage: &Stage, before: Option<&SharedCounts>) -> Result<SharedCounts, String> {
        let second = stage.second().ok_or("no second preparation counts")?;
        let left = before
            .filter(|b| b.second.level != second.level)
            .map_or(0, |b| b.second.flats_held - b.shared);
        let cap_retired = second.flats_released.checked_sub(left).ok_or_else(|| {
            format!(
                "a frame released {} flats, {left} held at the level it left",
                second.flats_released
            )
        })?;
        Ok(SharedCounts {
            second,
            shared: stage.flats_shared(),
            cap_retired,
        })
    }
}

/// A new stage of the group on `kind`, the one place where one is made:
/// the second preparation, levels kept 1, shared levels at `cap`.
pub fn shared_stage(kind: RendererKind, cap: Option<u64>) -> Result<Stage, String> {
    let mut stage = Stage::with_preparation(kind, Preparation::Second)?;
    stage.set_levels_kept(1);
    stage.set_shared_levels(cap);
    Ok(stage)
}

/// The kind's set-up frames' indices and its timed one's.
fn plan_of(kind: SharedKind) -> Result<(&'static [usize], usize), String> {
    kind.plan()
        .ok_or_else(|| format!("{}: not a kind with a set-up", kind.name()))
}

/// The kind's set-up on `stage`: `Stage::clear`, then the set-up frames
/// of [`SharedKind::plan`], each built, rendered and its stale rasters
/// released (on `metal` in place and waited for, on `cpu` and `simd` into
/// a scratch target). On `metal` the renderer's render times are then
/// taken and dropped. An error for `zoom`.
pub fn shared_setup(
    stage: &mut Stage,
    scene: &DemoScene,
    kind: SharedKind,
    views: &[View; 2],
    size: SurfaceSize,
    tile: TileSize,
) -> Result<(), String> {
    set_up(stage, scene, kind, views, size, tile).map(drop)
}

/// [`shared_setup`], with the counts of each of its frames in order.
fn set_up(
    stage: &mut Stage,
    scene: &DemoScene,
    kind: SharedKind,
    views: &[View; 2],
    size: SurfaceSize,
    tile: TileSize,
) -> Result<Vec<SharedCounts>, String> {
    let (order, _) = plan_of(kind)?;
    stage.clear()?;
    let mut counts: Vec<SharedCounts> = Vec::new();
    for &i in order {
        draw_one(stage, scene, &views[i], size, tile)?;
        counts.push(SharedCounts::after(stage, counts.last())?);
    }
    if let DemoRenderer::Metal(r) = stage.renderer() {
        r.take_render_times();
    }
    Ok(counts)
}

/// The kind's set-up as [`shared_setup`] draws it, then its timed view
/// drawn the same way: the counts of each set-up frame in order, then of
/// the timed frame. An error for `zoom`.
pub fn shared_rehearsal(
    stage: &mut Stage,
    scene: &DemoScene,
    kind: SharedKind,
    views: &[View; 2],
    size: SurfaceSize,
    tile: TileSize,
) -> Result<Vec<SharedCounts>, String> {
    let (_, timed) = plan_of(kind)?;
    let mut counts = set_up(stage, scene, kind, views, size, tile)?;
    draw_one(stage, scene, &views[timed], size, tile)?;
    counts.push(SharedCounts::after(stage, counts.last())?);
    Ok(counts)
}

/// The `shared-levels` unit `unit` (`{scene}-{W}x{H}`): its blocks, every
/// stage of them at [`SHARED_LEVELS_CAP`].
pub(in crate::workloads) fn shared_levels_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    shared_levels_blocks(h, &load_unit(unit)?, SHARED_LEVELS_CAP)
}

/// The blocks of a loaded unit, one for each of [`SharedKind::ALL`], every
/// stage of them at `cap`.
pub(super) fn shared_levels_blocks(
    h: &mut Host<'_>,
    u: &BenchUnit,
    cap: Option<u64>,
) -> Result<(), String> {
    let tile = h.tile();
    let samples = h.params.b2b_samples;
    for kind in SharedKind::ALL {
        let block = shared_levels_block(u.name, u.dims, kind);
        let views =
            shared_views(kind, u.home, u.dims).ok_or_else(|| format!("{block}: no second view"))?;
        let checked = shared_check(&block, u, kind, &views, tile, cap)?;
        if kind.plan().is_none() {
            let scene = (&u.demo, u.size, tile, samples);
            bench_time(h, &block, checked, scene, &views, false)?;
            continue;
        }
        let (stage, device, items) = checked;
        let mut frames = SharedFrames {
            stage,
            scene: &u.demo,
            kind,
            views,
            size: u.size,
            tile,
        };
        h.block(block, Pace::B2b, samples, &device, &mut frames, items)?;
    }
    Ok(())
}

/// The renderer of a `metal` stage.
fn metal_of(stage: &mut Stage) -> Result<&mut MetalRenderer, String> {
    match stage.renderer() {
        DemoRenderer::Metal(r) => Ok(r),
        _ => Err("a bench stage is metal's".into()),
    }
}

/// A block's `metal` stage after its check on views A, B, A and its
/// rehearsal, the device, and the block's items, as the module says.
pub(super) fn shared_check(
    block: &str,
    u: &BenchUnit,
    kind: SharedKind,
    views: &[View; 2],
    tile: TileSize,
    cap: Option<u64>,
) -> Result<Checked, String> {
    let fail = |e: String| format!("{block}: {e}");
    let mut reference = shared_stage(RendererKind::Simd, cap).map_err(fail)?;
    let mut stage = shared_stage(RendererKind::Metal, cap).map_err(fail)?;
    let r = metal_of(&mut stage).map_err(fail)?;
    r.set_probe(false).map_err(fail)?;
    let device = r.device().retain();
    let mut built: Vec<(Built, KeyLog)> = Vec::new();
    let mut logs: Vec<FlushLog> = Vec::new();
    let mut hashes: Vec<u64> = Vec::new();
    let mut counts: Vec<SharedCounts> = Vec::new();
    for (i, frame) in FRAMES.iter().enumerate() {
        let view = &views[i % 2];
        let mut target = Target::new(u.size);
        reference
            .draw_into(&u.demo, view, u.demo.background, tile, &mut target)
            .map_err(|e| fail(format!("reference: {e}")))?;
        let (b, pixels, keys) =
            draw(&mut stage, &u.demo, view, u.size, tile, true).map_err(fail)?;
        let got = pixels.expect("read");
        if got != target.as_bytes() {
            let n = got
                .chunks(4)
                .zip(target.as_bytes().chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            return Err(fail(format!(
                "frame {frame} differs from the reference at {n} pixels"
            )));
        }
        // Equal pixels do not show a reference at another setting; equal
        // counts do.
        let before = counts.last();
        let c = SharedCounts::after(&stage, before).map_err(fail)?;
        let want = SharedCounts::after(&reference, before).map_err(fail)?;
        if c != want {
            return Err(fail(format!(
                "frame {frame}: {c:?}, but the reference's {want:?}"
            )));
        }
        // `draw`'s release flushes nothing: the log is the render's.
        logs.push(metal_of(&mut stage).map_err(fail)?.flush_log());
        hashes.push(fnv1a64(&got));
        built.push((b, keys));
        counts.push(c);
    }
    let rehearsed = match kind.plan() {
        Some(_) => shared_rehearsal(&mut stage, &u.demo, kind, views, u.size, tile)
            .map_err(|e| fail(format!("rehearsal: {e}")))?
            .pop(),
        None => None,
    };
    let r = metal_of(&mut stage).map_err(fail)?;
    r.flush();
    let overflows = r.bound_overflows();
    if overflows != 0 {
        return Err(fail(format!(
            "bound_overflows is {overflows} after the check"
        )));
    }
    r.take_render_times();
    r.take_flush_times();

    let frames_are = if rehearsed.is_some() {
        "are its timed view, each after a clear and its set-up frames; the _T items are a timed \
         frame rehearsed after the check"
    } else {
        "alternate views A and B"
    };
    let mut items: Vec<(String, String)> = vec![
        (
            "pixels".into(),
            "equal to simd, views A, B, A; both under the second preparation, at the group's one \
             setting of shared levels"
                .into(),
        ),
        (
            "note".into(),
            format!(
                "{} frames {frames_are}; items are B after A, A after B, and the _A, _B, _A2 \
                 items the check's frames A, B, A; scene file {}; prepare_wall is the build and \
                 the release",
                kind.name(),
                u.source
            ),
        ),
    ];
    let steady: Vec<(&Built, &KeyLog)> = built[1..].iter().map(|(b, k)| (b, k)).collect();
    items.extend(steady_items(&steady, &logs[1..]));
    for (f, c) in FRAMES.iter().zip(&counts) {
        items.extend(second_items(f, &c.second));
    }
    items.push(("bound_overflows".into(), overflows.to_string()));
    if let Some(t) = &rehearsed {
        items.extend(second_items("T", &t.second));
    }
    let all: Vec<(&str, &SharedCounts)> = FRAMES
        .into_iter()
        .zip(&counts)
        .chain(rehearsed.iter().map(|t| ("T", t)))
        .collect();
    items.extend(
        all.iter()
            .map(|(f, c)| (format!("flats_shared_{f}"), c.shared.to_string())),
    );
    items.extend(
        all.iter()
            .map(|(f, c)| (format!("flats_cap_retired_{f}"), c.cap_retired.to_string())),
    );
    items.extend(
        FRAMES
            .iter()
            .zip(&hashes)
            .map(|(f, h)| (format!("frame_fnv_{f}"), format!("{h:016x}"))),
    );
    Ok((stage, device, items))
}

/// The frames of a block with a set-up: `setup`, untimed, is
/// [`shared_setup`]; `frame`, timed, is `bench_blocks::timed_frame` of the
/// kind's timed view, without markers.
pub(super) struct SharedFrames<'a> {
    pub(super) stage: Stage,
    pub(super) scene: &'a DemoScene,
    pub(super) kind: SharedKind,
    pub(super) views: [View; 2],
    pub(super) size: SurfaceSize,
    pub(super) tile: TileSize,
}

impl Frames for SharedFrames<'_> {
    fn setup(&mut self) -> Result<(), String> {
        shared_setup(
            &mut self.stage,
            self.scene,
            self.kind,
            &self.views,
            self.size,
            self.tile,
        )
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let (_, timed) = plan_of(self.kind)?;
        timed_frame(
            &mut self.stage,
            self.scene,
            &self.views[timed],
            self.size,
            self.tile,
            false,
        )
    }
}
