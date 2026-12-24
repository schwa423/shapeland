// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The regions an effect is needed over and what it is charged
//! (design/022, "Bounds" in section 1 and "Memory" in section 4;
//! design/035, "Terms").

use shapeland_damage::PixelRect;

use crate::rects::{grown, rounded_out};
use crate::{Charge, EffectFrame, Grid, Reads, TexelRect, reach, working_level};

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
        let grid = Grid {
            origin: self.origin,
            level: self.kernel.level,
        };
        let visible = self.whole_output().intersection(self.target);
        // Of an empty rect every growth below is empty.
        let output = grid.texels_touched(visible).grown([1, 1]);
        let input = grid.pixels(output.grown(self.kernel.reach_texels()));
        Regions {
            visible,
            output,
            input,
        }
    }

    /// The visible output if the target needed all of itself: cut by the
    /// clips alone.
    pub(crate) fn whole_output(&self) -> PixelRect {
        let output = match self.reads {
            Reads::Subtree => grown(self.bounds, self.kernel.reach()),
            Reads::Backdrop(_) => self.bounds,
        };
        output.intersection(self.clip)
    }
}

/// What a `Blur` or a `BackdropBlur` of m = `level` is charged, as if
/// everything missed. Its area is the input's. Its passes are m + 3: the
/// render of the input, m halvings and two directions. Its images are the
/// input at full size and the output, at four bytes a texel; its scratch the
/// `level` halvings of the input and the first blur direction, at eight. The
/// first direction, along x, has the output's columns and the rows that the
/// second reads: those of the halved input. Empty regions are charged
/// nothing, and a charge past `u64::MAX` is `u64::MAX`.
pub fn blur_charge(regions: &Regions, level: u32) -> Charge {
    if regions.input.is_empty() {
        return Charge::default();
    }
    let input = regions.input.area();
    let output = regions.output.0;
    // Each halving has a quarter of the texels of the one before.
    let halvings: u64 = (1..=level).map(|i| input >> (2 * i)).sum();
    // The rows are whole texels, and neither side is negative.
    let rows = regions.input.height() >> level;
    let first = (output.width() as u64).saturating_mul(rows as u64);
    // A sigma without limit makes regions without limit: a charge that
    // wrapped around would seem to fit.
    Charge {
        area: input,
        passes: u64::from(level) + 3,
        images: input.saturating_add(output.area()).saturating_mul(4),
        scratch: first.saturating_add(halvings).saturating_mul(8),
    }
}

/// The bounds of a `ShapeShadow`, in pixels of the target drawn into: the
/// caster's bounds (x0, y0, x1, y1) moved by the offset, grown by the reach
/// and a texel, rounded out. Never cut to a view.
pub fn shadow_bounds(caster: [f64; 4], offset: [f64; 2], sigma: f64) -> PixelRect {
    let [x0, y0, x1, y1] = caster;
    if x0 >= x1 || y0 >= y1 {
        return PixelRect::EMPTY;
    }
    let [dx, dy] = offset;
    let texel = 1u32 << working_level(sigma);
    let by = f64::from(reach(sigma)) + f64::from(texel);
    rounded_out([x0 + dx - by, y0 + dy - by, x1 + dx + by, y1 + dy + by])
}
