// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The geometry of the 2.5D plan's projected shadow (design/022, sections
//! 3b and 3c): where it lands, what it damages and how soft it is. Nothing
//! here draws it.
//!
//! Planes are parallel and drawn without perspective, so a point of a plane
//! is a screen position in pixels. Heights use the same unit.

use shapeland_damage::PixelRect;

use crate::rects::rounded_out;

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
        let in_order = receiver < caster && caster < light.height;
        in_order.then_some(Self {
            scale: (light.height - receiver) / (light.height - caster),
            about: light.at,
        })
    }

    /// Where a point of the caster's plane lands.
    pub fn point(&self, p: [f64; 2]) -> [f64; 2] {
        // s·p + (1 − s)·ℓ, written so that ℓ itself stays exactly in place.
        [0, 1].map(|i| self.about[i] + self.scale * (p[i] - self.about[i]))
    }

    /// Where a box (x0, y0, x1, y1) of the caster's plane lands.
    pub fn bounds(&self, bounds: [f64; 4]) -> [f64; 4] {
        // s is above 0, so the corners keep their order.
        let [x0, y0, x1, y1] = bounds;
        let [x0, y0] = self.point([x0, y0]);
        let [x1, y1] = self.point([x1, y1]);
        [x0, y0, x1, y1]
    }

    /// How far the shadow moves when the light moves sideways by `by`.
    pub fn light_moved(&self, by: [f64; 2]) -> [f64; 2] {
        by.map(|v| (1.0 - self.scale) * v)
    }

    /// How far the shadow moves when the caster moves sideways by `by`.
    pub fn caster_moved(&self, by: [f64; 2]) -> [f64; 2] {
        by.map(|v| self.scale * v)
    }

    /// The point of the sharp shadow that says whether the point ℓ + `a` of
    /// a light with an area is hidden from the receiver's point `q`:
    /// q + k·a, k = s − 1 (section 3c).
    pub fn hides(&self, q: [f64; 2], a: [f64; 2]) -> [f64; 2] {
        let k = self.scale - 1.0;
        [0, 1].map(|i| q[i] + k * a[i])
    }

    /// The size of the penumbra that a size `of` of the light makes: k times
    /// it. The sigma of the blur for a Gaussian light of that sigma; the
    /// penumbra's width for a round light of that diameter.
    pub fn penumbra(&self, of: f64) -> f64 {
        (self.scale - 1.0) * of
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
    if old == new {
        return Vec::new();
    }
    let mut damage = Vec::new();
    for receiver in receivers {
        for cast in [old, new] {
            if let Some(p) = Projection::new(cast.light, cast.height, receiver.height) {
                let landing = rounded_out(p.bounds(cast.bounds));
                damage.push(landing.intersection(receiver.bounds));
            }
        }
    }
    if old.bounds != new.bounds || old.height != new.height {
        damage.extend([rounded_out(old.bounds), rounded_out(new.bounds)]);
    }
    damage.retain(|r| !r.is_empty());
    damage
}
