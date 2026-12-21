// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crossing blocks' set-up sequence (design/018, section 5): the
//! set-up frames of each crossing kind, the view it times, and an untimed
//! rehearsal of its timed frame, on every renderer kind.

use spinext_core::{SurfaceSize, TileSize};

use super::bench::SecondKind;
use crate::demo::frame::{DemoScene, SecondBuilt, Stage};
use crate::demo::view::View;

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
    let _ = (stage, scene, kind, views, size, tile);
    todo!("h0: crossing_setup")
}

/// The view a kind times: B for the `-in` kinds, A for the `-out`
/// kinds; `None` for a kind that is not one of the four.
pub fn crossing_timed(kind: SecondKind, views: &[View; 2]) -> Option<View> {
    let _ = (kind, views);
    todo!("h0: crossing_timed")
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
    let _ = (stage, scene, kind, views, size, tile);
    todo!("h0: crossing_rehearsal")
}
