// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Effect space: its scale, its texels, and how damage grows in it
//! (design/022, "Terms" and section 5).

use shapeland_damage::PixelRect;

use crate::Limits;

/// A rect of texels: 2^m pixels a side each, texel (0, 0) having its first
/// corner at the effect's origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TexelRect(pub PixelRect);

impl TexelRect {
    /// This rect grown by `by` texels on both sides of each axis. An empty
    /// rect stays empty.
    pub fn grown(self, by: [u32; 2]) -> Self {
        let _ = by;
        todo!("e4")
    }
}

/// The m of an effect of the given sigma, in device pixels:
/// max(0, ⌊log2(sigma / 2.5)⌋), so that from 2.5 pixels up sigma is 2.5 to
/// 5 texels.
pub fn working_level(sigma: f64) -> u32 {
    let _ = sigma;
    todo!("e4")
}

/// Where a Gaussian of the given sigma is cut: ⌈3 sigma⌉, in pixels.
pub fn reach(sigma: f64) -> u32 {
    let _ = sigma;
    todo!("e4")
}

/// Whether a blur of this sigma, in pixels of the target drawn into, is
/// drawn as its input ([`Limits::least_sigma`]).
pub fn draws_input(sigma: f64, limits: &Limits) -> bool {
    let _ = (sigma, limits);
    todo!("e4")
}

/// A blur's parameters as its passes read them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kernel {
    /// Sigma along x and y, in device pixels.
    pub sigma: [f64; 2],
    /// The m of the grid it is computed in. The caller chooses it:
    /// [`working_level`] where both sigmas are equal.
    pub level: u32,
}

impl Kernel {
    /// [`reach`] on each axis.
    pub fn reach(&self) -> [u32; 2] {
        todo!("e4")
    }

    /// ⌈reach / 2^m⌉ on each axis: how many texels away a texel is read.
    pub fn reach_texels(&self) -> [u32; 2] {
        todo!("e4")
    }
}

/// The grid an effect is computed in, placed on the target drawn into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// The effect's origin, a whole pixel of the target.
    pub origin: [i32; 2],
    /// The m of its texels.
    pub level: u32,
}

impl Grid {
    /// T(d): the texels that `pixels` touches.
    pub fn texels_touched(&self, pixels: PixelRect) -> TexelRect {
        let _ = pixels;
        todo!("e4")
    }

    /// The pixels that `texels` cover.
    pub fn pixels(&self, texels: TexelRect) -> PixelRect {
        let _ = texels;
        todo!("e4")
    }

    /// The pixels whose value the enlargement's linear filter takes from
    /// any of `texels`: those they cover, grown by half a texel, or by
    /// nothing at m = 0.
    pub fn pixels_shown_by(&self, texels: TexelRect) -> PixelRect {
        let _ = texels;
        todo!("e4")
    }
}

/// What damage inside a blur becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grown {
    /// The texels of the output that change.
    pub output: TexelRect,
    /// The pixels of the target drawn into that change.
    pub landing: PixelRect,
}

/// Section 5's rule: what one rect of damage changes, inside a blur whose
/// origin is at `origin`, its output cut by `clip`. Empty damage changes
/// nothing. The three rects are in the target's pixels; nested effects
/// apply the rule once a level, innermost first.
pub fn grow_damage(damage: PixelRect, origin: [i32; 2], kernel: &Kernel, clip: PixelRect) -> Grown {
    let _ = (damage, origin, kernel, clip);
    todo!("e4")
}
