// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thresholds of design/022 as design/035 amends it, in one place.

/// The most rects a kept level's pending damage is held as. Over it, one
/// rect that holds them all takes their place.
pub(crate) const PENDING_RECTS: usize = 64;

/// The thresholds design/022 sets and may move, and the limits that the root
/// session sets on its own display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// The most effect nodes on a path from the root, across sessions.
    pub depth: u32,
    /// The bytes of a display's effect targets, scratch and coverage
    /// images, in display areas (the display's pixels at four bytes each).
    pub display_areas: u32,
    /// The most pixels drawn again in a frame, if the root sets it.
    pub area: Option<u64>,
    /// The most passes in a frame, if the root sets it.
    pub passes: Option<u64>,
    /// A sigma under this many texels of the target drawn into is drawn as
    /// the input.
    pub least_sigma: f64,
}

impl Limits {
    /// The values of design/035: nothing but depth and bytes is limited.
    pub const DEFAULT: Self = Self {
        depth: 4,
        display_areas: 6,
        area: None,
        passes: None,
        least_sigma: 0.3,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}
