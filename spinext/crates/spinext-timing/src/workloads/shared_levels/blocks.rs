// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `shared-levels` blocks' stages, set-up, check and timed frames
//! (macOS), as `bench_second.rs` and `crossing.rs` have theirs.
//!
//! Before timing, a new `metal` stage draws views A, B and A again, each
//! frame equal byte for byte to the one a new `simd` stage draws in the
//! same order, for both scenes; both stages are [`shared_stage`]'s, of
//! the group's one setting. For a kind with a set-up, the check's stage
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

use spinext_core::{SurfaceSize, TileSize};

use super::super::bench_blocks::{BenchUnit, Checked, load_unit};
use super::super::host::{FrameOut, Frames, Host};
use super::{SHARED_LEVELS_CAP, SharedKind};
use crate::demo::frame::{DemoScene, SecondBuilt, Stage};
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

/// A new stage of the group on `kind`, the one place where one is made:
/// the second preparation, levels kept 1, shared levels at `cap`.
pub fn shared_stage(kind: RendererKind, cap: Option<u64>) -> Result<Stage, String> {
    let _ = (kind, cap);
    todo!("sl2")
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
    let _ = (stage, scene, kind, views, size, tile);
    todo!("sl2")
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
    let _ = (stage, scene, kind, views, size, tile);
    todo!("sl2")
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
    let _ = (h, u, cap);
    todo!("sl2")
}

/// A block's `metal` stage after its check on views A, B, A and its
/// rehearsal, the device, and the block's items, as the module says.
#[cfg_attr(not(test), expect(dead_code, reason = "sl2"))]
pub(super) fn shared_check(
    block: &str,
    u: &BenchUnit,
    kind: SharedKind,
    views: &[View; 2],
    tile: TileSize,
    cap: Option<u64>,
) -> Result<Checked, String> {
    let _ = (block, u, kind, views, tile, cap);
    todo!("sl2")
}

/// The frames of a block with a set-up: `setup`, untimed, is
/// [`shared_setup`]; `frame`, timed, is `bench_blocks::timed_frame` of the
/// kind's timed view, without markers.
#[cfg_attr(not(test), expect(dead_code, reason = "sl2"))]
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
        let _ = (&self.stage, self.scene, self.kind, self.views);
        let _ = (self.size, self.tile);
        todo!("sl2")
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        todo!("sl2")
    }
}
