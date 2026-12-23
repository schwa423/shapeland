// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The geometry of the 2.5D plan's projected shadow (design/022, sections
//! 3b and 3c): where it lands, what it damages and how soft it is. Nothing
//! here draws it.
//!
//! Planes are parallel and drawn without perspective, so a point of a plane
//! is a screen position in pixels. Heights use the same unit.

use shapeland_damage::PixelRect;

/// A light above the planes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// The point under it (ℓ).
    pub at: [f64; 2],
    /// Its height (L).
    pub height: f64,
}

/// How a caster's plane is carried to a receiver's by a light:
/// q = s·p + (1 − s)·ℓ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    /// s = (L − h_r) / (L − h_c), above 1.
    pub scale: f64,
    /// The point that stays where it is (ℓ).
    pub about: [f64; 2],
}

impl Projection {
    /// The projection of a plane at height `caster` onto one at height
    /// `receiver`; `None` unless receiver < caster < the light's height.
    pub fn new(light: Light, caster: f64, receiver: f64) -> Option<Self> {
        let _ = (light, caster, receiver);
        todo!("e4")
    }

    /// Where a point of the caster's plane lands.
    pub fn point(&self, p: [f64; 2]) -> [f64; 2] {
        let _ = p;
        todo!("e4")
    }

    /// Where a box (x0, y0, x1, y1) of the caster's plane lands.
    pub fn bounds(&self, bounds: [f64; 4]) -> [f64; 4] {
        let _ = bounds;
        todo!("e4")
    }

    /// How far the shadow moves when the light moves sideways by `by`.
    pub fn light_moved(&self, by: [f64; 2]) -> [f64; 2] {
        let _ = by;
        todo!("e4")
    }

    /// How far the shadow moves when the caster moves sideways by `by`.
    pub fn caster_moved(&self, by: [f64; 2]) -> [f64; 2] {
        let _ = by;
        todo!("e4")
    }

    /// The point of the sharp shadow that says whether the point ℓ + `a` of
    /// a light with an area is hidden from the receiver's point `q`:
    /// q + k·a, k = s − 1 (section 3c).
    pub fn hides(&self, q: [f64; 2], a: [f64; 2]) -> [f64; 2] {
        let _ = (q, a);
        todo!("e4")
    }

    /// The size of the penumbra that a size `of` of the light makes: k times
    /// it. The sigma of the blur for a Gaussian light of that sigma; the
    /// penumbra's width for a round light of that diameter.
    pub fn penumbra(&self, of: f64) -> f64 {
        let _ = of;
        todo!("e4")
    }
}

/// A caster under a light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast {
    /// The light.
    pub light: Light,
    /// The caster's height.
    pub height: f64,
    /// The bounds of the caster's outline, as its ancestors' clips cut it.
    pub bounds: [f64; 4],
}

/// A plane that shadows land on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Receiver {
    /// Its height.
    pub height: f64,
    /// The bounds of its background shape.
    pub bounds: PixelRect,
}

/// What changing `old` into `new` damages: on every receiver below, the old
/// landing and the new, cut to the receiver; and the caster's own old and
/// new bounds if its bounds or height changed, not if only the light did.
/// Rounded out to pixels, without empty rects; nothing for no change.
pub fn projected_damage(old: &Cast, new: &Cast, receivers: &[Receiver]) -> Vec<PixelRect> {
    let _ = (old, new, receivers);
    todo!("e4")
}
