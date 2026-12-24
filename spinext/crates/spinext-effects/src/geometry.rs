// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the passes of one blur write and with which weights, the same for
//! both forms.

use shapeland_damage::PixelRect;
use shapeland_effects::{Kernel, Region, TexelRect};

use crate::BlurJob;

/// The bytes of a texel of scratch: four 16-bit floats.
pub(crate) const SCRATCH_TEXEL: u64 = 8;

/// The most texels away that a blur's passes read on an axis. The axis that
/// gives the level needs at most 15; the other one may ask for more, with a
/// sigma many times as large, and [`crate::Blurs`] draws no such blur.
pub const MOST_REACH: u32 = 256;

/// The bytes of scratch held once `needed` are asked of `held`. It grows by
/// a quarter at least, so that a growing sigma seldom makes a new buffer.
pub(crate) fn grown_scratch(held: u64, needed: u64) -> u64 {
    if needed <= held {
        return held;
    }
    let texels = held / SCRATCH_TEXEL;
    needed.max(SCRATCH_TEXEL * (texels + texels / 4))
}

/// The texels one pass writes, in the grid of its own level.
#[derive(Clone, Debug)]
pub(crate) struct Stage {
    /// No two overlap and none is empty.
    pub rects: Vec<PixelRect>,
    /// The least rect that holds them all: what scratch holds of the pass.
    pub over: PixelRect,
}

impl Stage {
    fn of(region: Region) -> Self {
        let rects = region.into_rects();
        let over = rects.iter().fold(PixelRect::EMPTY, |all, r| all.union(*r));
        Self { rects, over }
    }

    /// `rects`, each grown by `by` texels on both sides.
    fn grown(rects: &[PixelRect], by: [u32; 2]) -> Self {
        let mut region = Region::default();
        for r in rects {
            region.add(TexelRect(*r).grown(by).0);
        }
        Self::of(region)
    }

    /// The four texels that each of this stage's is the mean of.
    fn before_halving(&self) -> Self {
        let twice = |r: &PixelRect| PixelRect::new(2 * r.x0, 2 * r.y0, 2 * r.x1, 2 * r.y1);
        Self {
            rects: self.rects.iter().map(twice).collect(),
            over: twice(&self.over),
        }
    }
}

/// The passes of one blur, from the output back: each writes what the next
/// one reads.
#[derive(Clone, Debug)]
pub(crate) struct BlurStages {
    /// The input halved once, twice, ... `level` times, into scratch.
    pub halved: Vec<Stage>,
    /// The blur along x, into scratch.
    pub first: Stage,
    /// The blur along y, into the output.
    pub second: Stage,
    /// The weights along x and y of the texels 0, 1, ... away.
    pub weights: [Vec<f32>; 2],
}

impl BlurStages {
    /// `None` for a job of no texels.
    pub(crate) fn new(job: &BlurJob) -> Option<Self> {
        let texels: Vec<PixelRect> = job.texels.iter().map(|t| t.0).collect();
        let second = Stage::grown(&texels, [0, 0]);
        if second.rects.is_empty() {
            return None;
        }
        let [x, y] = job.kernel.reach_texels();
        let first = Stage::grown(&second.rects, [0, y]);
        let mut halved = Vec::new();
        for _ in 0..job.kernel.level {
            let finer = match halved.last() {
                None => Stage::grown(&first.rects, [x, 0]),
                Some(coarser) => Stage::before_halving(coarser),
            };
            halved.push(finer);
        }
        halved.reverse();
        Some(Self {
            halved,
            first,
            second,
            weights: [0, 1].map(|axis| weights(&job.kernel, axis)),
        })
    }

    /// The bytes of scratch the passes hold together.
    pub(crate) fn scratch_bytes(&self) -> u64 {
        let stages = self.halved.iter().chain([&self.first]);
        SCRATCH_TEXEL * stages.map(|s| s.over.area()).sum::<u64>()
    }
}

/// The weights of a Gaussian on one axis, of the texels 0 to the reach away.
/// Those of both sides together sum to 1.
fn weights(kernel: &Kernel, axis: usize) -> Vec<f32> {
    let sigma = kernel.sigma[axis] / f64::from(1u32 << kernel.level);
    // What the halvings and the enlargement add, in square texels (D-114).
    let added = if kernel.level == 0 { 0.0 } else { 0.25 };
    let variance = sigma * sigma - added;
    let mut one_side = vec![1.0];
    if variance > 0.0 {
        let away = 1..=kernel.reach_texels()[axis];
        one_side.extend(away.map(|k| (-0.5 * f64::from(k * k) / variance).exp()));
    }
    let sum = 2.0 * one_side.iter().sum::<f64>() - 1.0;
    one_side.iter().map(|w| (w / sum) as f32).collect()
}
