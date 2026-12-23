// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The regions an effect is needed over and the bytes it is charged
//! (design/022, "Bounds" in section 1 and "Memory" in section 4).

use shapeland_damage::PixelRect;

use crate::{EffectFrame, TexelRect};

/// The regions of an effect in one frame. All are empty where the visible
/// output is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Regions {
    /// The visible output, in pixels of the target drawn into. For a blur,
    /// the subtree's bounds grown by the reach; for a backdrop blur, the
    /// region itself; cut by [`EffectFrame::clip`] and
    /// [`EffectFrame::target`].
    pub visible: PixelRect,
    /// The output (level one): the texels the visible output touches, grown
    /// by one texel.
    pub output: TexelRect,
    /// The input (level two): the output grown by the kernel's reach in
    /// texels, in pixels of the target drawn into. This, and not `visible`,
    /// is what an effect inside this one is cut to.
    pub input: PixelRect,
}

impl EffectFrame {
    /// The regions this effect is needed over, from the scene alone:
    /// whatever `draw`, `opacity` and `damage` say, and whatever is kept.
    pub fn regions(&self) -> Regions {
        todo!("e4")
    }
}

/// The bytes an effect of m = `level` is charged, as if everything missed:
/// the input at full size and the output at four bytes a texel; the first
/// blur direction (as many texels as the output) and the `level` halvings
/// of the input at eight.
pub fn blur_charge(regions: &Regions, level: u32) -> u64 {
    let _ = (regions, level);
    todo!("e4")
}

/// The bounds of a `ShapeShadow`, in pixels of the target drawn into: the
/// caster's bounds (x0, y0, x1, y1) moved by the offset, grown by the reach
/// and a texel, rounded out. Never cut to a view.
pub fn shadow_bounds(caster: [f64; 4], offset: [f64; 2], sigma: f64) -> PixelRect {
    let _ = (caster, offset, sigma);
    todo!("e4")
}
