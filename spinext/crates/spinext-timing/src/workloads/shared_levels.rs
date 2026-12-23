// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `shared-levels` blocks (design/027, section 5): level crossings on
//! a stage whose layer may hold the paths without curves once for all
//! levels (`Stage::set_shared_levels`), and a zoom frame, by
//! `bench-second`'s frame builder, checks and items, at levels kept 1.
//!
//! The group is opt-in ([`super::SHARED_LEVELS_UNITS`]: Tiger and Paris
//! at 1280 × 800). A unit runs one block for each of [`SharedKind::ALL`].
//! Every stage of the group, of a check or timed, has the one setting
//! [`SHARED_LEVELS_CAP`], so two builds that differ in it alone time the
//! same blocks. `--bench-only` does not apply.
//!
//! This file is plain Rust on every host; `blocks` (macOS) draws.

use super::bench::{BenchKind, crossing_views, scripted_views};
use crate::demo::view::View;

#[cfg(target_os = "macos")]
pub mod blocks;
#[cfg(all(test, target_os = "macos"))]
mod tests;

/// The setting of every stage of the group: the cap in bytes given to
/// `Stage::set_shared_levels`, or `None`, off.
pub const SHARED_LEVELS_CAP: Option<u64> = Some(16_000_000);

/// A `shared-levels` block's kind. A is home and B home times
/// [`super::bench::CROSS_ZOOM`] ([`super::bench::crossing_views`]), so
/// that a frame of one after the other changes the layer's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedKind {
    /// `in-cold`: set-up `Stage::clear`, A; timed B. `bench-second`'s
    /// `crossing-in`.
    InCold,
    /// `out-cold`: set-up `Stage::clear`, B; timed A. `bench-second`'s
    /// `crossing-out`.
    OutCold,
    /// `out-seen`: set-up `Stage::clear`, A, B; timed A, every path of
    /// which was drawn since the clear, at a level no longer held.
    OutSeen,
    /// `zoom`: `bench-second`'s `zoom`, frames alternating two views of
    /// one level, with no set-up.
    Zoom,
}

impl SharedKind {
    /// Every kind, in the order a unit runs them.
    pub const ALL: [SharedKind; 4] = [
        SharedKind::InCold,
        SharedKind::OutCold,
        SharedKind::OutSeen,
        SharedKind::Zoom,
    ];

    /// `in-cold`, `out-cold`, `out-seen`, `zoom`.
    pub fn name(self) -> &'static str {
        match self {
            SharedKind::InCold => "in-cold",
            SharedKind::OutCold => "out-cold",
            SharedKind::OutSeen => "out-seen",
            SharedKind::Zoom => "zoom",
        }
    }

    /// The indices into the block's views of the set-up's frames, drawn
    /// in order after a `Stage::clear`, and of the timed frame; `None`
    /// for `zoom`, which has no set-up.
    pub fn plan(self) -> Option<(&'static [usize], usize)> {
        match self {
            SharedKind::InCold => Some((&[0], 1)),
            SharedKind::OutCold => Some((&[1], 0)),
            SharedKind::OutSeen => Some((&[0, 1], 0)),
            SharedKind::Zoom => None,
        }
    }
}

/// The two views of a `kind` block from the scene's home view on a
/// surface of `size`: [`super::bench::crossing_views`]' A and B, for
/// `zoom` [`super::bench::scripted_views`]' of
/// [`super::bench::BenchKind::Zoom`]; `None` where those are.
pub fn shared_views(kind: SharedKind, home: View, size: (u32, u32)) -> Option<[View; 2]> {
    match kind {
        SharedKind::InCold | SharedKind::OutCold | SharedKind::OutSeen => {
            crossing_views(home, size)
        }
        SharedKind::Zoom => scripted_views(BenchKind::Zoom, home, size),
    }
}

/// A `shared-levels` block's name: `shared-levels/{scene}-{W}x{H}/{kind};
/// metal in place; b2b warm; no markers`.
pub fn shared_levels_block(scene: &str, size: (u32, u32), kind: SharedKind) -> String {
    format!(
        "shared-levels/{scene}-{}x{}/{}; metal in place; b2b warm; no markers",
        size.0,
        size.1,
        kind.name()
    )
}
