// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crossing blocks' set-up sequence (design/018, section 5): the
//! set-up frames of each crossing kind, the view it times, and an untimed
//! rehearsal of its timed frame, on every renderer kind.

use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::Hooks;

use super::bench::SecondKind;
use super::bench_blocks::draw;
use crate::demo::frame::{DemoRenderer, DemoScene, SecondBuilt, Stage};
use crate::demo::view::{RendererKind, View};

/// A crossing kind's set-up: whether it starts with `Stage::clear`, and
/// the indices into `[A, B]` of its set-up views in order; `None` for a
/// kind that is not one of the four.
fn plan(kind: SecondKind) -> Option<(bool, &'static [usize])> {
    match kind {
        SecondKind::CrossingIn => Some((true, &[0])),
        SecondKind::CrossingOut => Some((true, &[1])),
        SecondKind::CrossingBackIn => Some((false, &[1, 0])),
        SecondKind::CrossingBackOut => Some((false, &[0, 1])),
        SecondKind::Bench(_) | SecondKind::Crossing => None,
    }
}

/// One untimed frame of `view` on `stage`: on `metal` by
/// [`draw`] (in place, waited for, stale rasters released), on `cpu` and
/// `simd` by `Stage::draw_into` into a scratch target.
pub(super) fn draw_one(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: TileSize,
) -> Result<(), String> {
    if stage.kind() == RendererKind::Metal {
        draw(stage, scene, view, size, tile, false)?;
    } else {
        let mut target = Target::new(size);
        stage.draw_into(scene, view, scene.background, tile, &mut target)?;
    }
    Ok(())
}

/// The kind's set-up frames drawn on `stage` (`Stage::clear` first for
/// the cold kinds), each built, rendered and its stale rasters
/// released: on `metal` as `bench_blocks::draw` does (in place, waited
/// for), on `cpu` and `simd` by `Stage::draw_into` into a scratch
/// target. On `metal` the renderer's render times are taken and
/// dropped before it returns, so none is left for a later frame's
/// rows. An error for a kind that is not one of the four.
pub fn crossing_setup(
    stage: &mut Stage,
    scene: &DemoScene,
    kind: SecondKind,
    views: &[View; 2],
    size: SurfaceSize,
    tile: TileSize,
) -> Result<(), String> {
    let (clear, order) =
        plan(kind).ok_or_else(|| format!("{}: not a crossing kind with set-up", kind.name()))?;
    if clear {
        stage.clear()?;
    }
    for &i in order {
        draw_one(stage, scene, &views[i], size, tile)?;
    }
    if let DemoRenderer::Metal(r) = stage.renderer() {
        r.take_render_times();
    }
    Ok(())
}

/// The view a kind times: B for the `-in` kinds, A for the `-out`
/// kinds; `None` for a kind that is not one of the four.
pub fn crossing_timed(kind: SecondKind, views: &[View; 2]) -> Option<View> {
    match kind {
        SecondKind::CrossingIn | SecondKind::CrossingBackIn => Some(views[1]),
        SecondKind::CrossingOut | SecondKind::CrossingBackOut => Some(views[0]),
        SecondKind::Bench(_) | SecondKind::Crossing => None,
    }
}

/// `crossing_setup`, then the timed view drawn the same way: what that
/// frame's build did.
pub fn crossing_rehearsal(
    stage: &mut Stage,
    scene: &DemoScene,
    kind: SecondKind,
    views: &[View; 2],
    size: SurfaceSize,
    tile: TileSize,
) -> Result<SecondBuilt, String> {
    crossing_setup(stage, scene, kind, views, size, tile)?;
    let view = crossing_timed(kind, views)
        .ok_or_else(|| format!("{}: not a crossing kind with set-up", kind.name()))?;
    draw_one(stage, scene, &view, size, tile)?;
    stage
        .second()
        .ok_or_else(|| "no second preparation counts".to_string())
}
