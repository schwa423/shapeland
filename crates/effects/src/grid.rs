// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Effect space: its scale, its texels, and how damage grows in it
//! (design/022, "Terms" and section 5).

use shapeland_damage::PixelRect;

use crate::Limits;
use crate::rects::{clamped, from_origin, grown, onto_target};

/// A rect of texels: 2^m pixels a side each, texel (0, 0) having its first
/// corner at the effect's origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TexelRect(pub PixelRect);

impl TexelRect {
    /// This rect grown by `by` texels on both sides of each axis. An empty
    /// rect stays empty.
    pub fn grown(self, by: [u32; 2]) -> Self {
        Self(grown(self.0, by))
    }
}

/// The m of an effect of the given sigma, in device pixels:
/// max(0, ⌊log2(sigma / 2.5)⌋), so that from 2.5 pixels up sigma is 2.5 to
/// 5 texels.
pub fn working_level(sigma: f64) -> u32 {
    // sigma / 2^m is at least 2.5 as long as sigma is at least 5 · 2^(m - 1).
    // Compared so and not by a logarithm, a sigma on a boundary is exact. No
    // sigma needs more than 31: such texels are as wide as all of `i32`.
    let mut level = 0;
    while level < 31 && sigma >= 5.0 * f64::from(1u32 << level) {
        level += 1;
    }
    level
}

/// Where a Gaussian of the given sigma is cut: ⌈3 sigma⌉, in pixels.
pub fn reach(sigma: f64) -> u32 {
    (3.0 * sigma).ceil() as u32
}

/// Whether a blur of this sigma, in pixels of the target drawn into, is
/// drawn as its input ([`Limits::least_sigma`]).
pub fn draws_input(sigma: f64, limits: &Limits) -> bool {
    sigma < limits.least_sigma
}

/// A blur's parameters as its passes read them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kernel {
    /// Sigma along x and y, in device pixels.
    pub sigma: [f64; 2],
    /// The m of the grid it is computed in. The caller chooses it:
    /// [`working_level`] of the smaller sigma.
    pub level: u32,
}

impl Kernel {
    /// [`reach`] on each axis.
    pub fn reach(&self) -> [u32; 2] {
        self.sigma.map(reach)
    }

    /// ⌈reach / 2^m⌉ on each axis: how many texels away a texel is read.
    pub fn reach_texels(&self) -> [u32; 2] {
        self.reach().map(|r| r.div_ceil(1 << self.level))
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
        if pixels.is_empty() {
            return TexelRect(PixelRect::EMPTY);
        }
        // Texels are whole from the origin on, to its left too: the first is
        // rounded down and the last up, whatever the sign.
        let texel = 1i64 << self.level;
        let down = |v: i32| i64::from(v).div_euclid(texel);
        let up = |v: i32| -(-i64::from(v)).div_euclid(texel);
        let p = from_origin(pixels, self.origin);
        TexelRect(clamped([down(p.x0), down(p.y0), up(p.x1), up(p.y1)]))
    }

    /// The pixels that `texels` cover.
    pub fn pixels(&self, texels: TexelRect) -> PixelRect {
        let TexelRect(t) = texels;
        let texel = 1i64 << self.level;
        let pixels = clamped([t.x0, t.y0, t.x1, t.y1].map(|v| i64::from(v) * texel));
        onto_target(pixels, self.origin)
    }

    /// The pixels whose value the enlargement's linear filter takes from
    /// any of `texels`: those they cover, grown by half a texel, or by
    /// nothing at m = 0.
    pub fn pixels_shown_by(&self, texels: TexelRect) -> PixelRect {
        let half_a_texel = (1u32 << self.level) / 2;
        grown(self.pixels(texels), [half_a_texel; 2])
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
    let grid = Grid {
        origin,
        level: kernel.level,
    };
    let output = grid.texels_touched(damage).grown(kernel.reach_texels());
    Grown {
        output,
        landing: grid.pixels_shown_by(output).intersection(clip),
    }
}
