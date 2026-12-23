// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thresholds of design/022, in one place.

/// The most rects a kept level's pending damage is held as. Over it, one
/// rect that holds them all takes their place.
pub(crate) const PENDING_RECTS: usize = 64;

/// The thresholds design/022 sets and may move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// The most effect nodes on a path from the root, across sessions.
    pub depth: u32,
    /// The most effects drawn on a display.
    pub effects: u32,
    /// The most backdrop regions drawn on a display.
    pub backdrops: u32,
    /// The bytes of a display's effect targets, scratch and coverage
    /// images, in display areas (the display's pixels at four bytes each).
    pub display_areas: u32,
    /// A sigma under this many texels of the target drawn into is drawn as
    /// the input.
    pub least_sigma: f64,
}

impl Limits {
    /// The values of design/022.
    pub const DEFAULT: Self = Self {
        depth: 4,
        effects: 16,
        backdrops: 4,
        display_areas: 6,
        least_sigma: 0.3,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}
