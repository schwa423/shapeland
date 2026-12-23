// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of this crate share: seeded numbers and sets of cells.
//! Nothing here calls the crate's own rules.

// Each test file uses its own part of this module.
#![allow(dead_code)]

pub mod world;

use std::collections::BTreeSet;

use shapeland_damage::PixelRect;

/// A pixel or a texel.
pub type Cell = (i32, i32);

/// A rect, in the order x0, y0, x1, y1.
pub fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> PixelRect {
    PixelRect::new(x0, y0, x1, y1)
}

/// `r` moved by `by`.
pub fn moved(r: PixelRect, by: [i32; 2]) -> PixelRect {
    rect(r.x0 + by[0], r.y0 + by[1], r.x1 + by[0], r.y1 + by[1])
}

/// The cells of a rect, row by row.
pub fn cells(r: PixelRect) -> impl Iterator<Item = Cell> {
    (r.y0..r.y1).flat_map(move |y| (r.x0..r.x1).map(move |x| (x, y)))
}

/// Whether a rect has a cell.
pub fn has(r: PixelRect, c: Cell) -> bool {
    r.x0 <= c.0 && c.0 < r.x1 && r.y0 <= c.1 && c.1 < r.y1
}

/// The cells of any of the rects.
pub fn cells_of(rects: impl IntoIterator<Item = PixelRect>) -> BTreeSet<Cell> {
    rects.into_iter().flat_map(cells).collect()
}

/// A seeded generator (splitmix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    /// Uniform in lo..hi.
    pub fn int(&mut self, lo: i32, hi: i32) -> i32 {
        assert!(lo < hi);
        let span = (i64::from(hi) - i64::from(lo)) as u64;
        (i64::from(lo) + (self.bits() % span) as i64) as i32
    }

    /// Uniform in lo..hi.
    pub fn real(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.bits() >> 11) as f64 / (1u64 << 53) as f64)
    }

    /// True once in `n`.
    pub fn one_in(&mut self, n: i32) -> bool {
        self.int(0, n) == 0
    }

    pub fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.int(0, of.len() as i32) as usize]
    }

    /// A rect of at least one cell inside `within`.
    pub fn rect_in(&mut self, within: PixelRect) -> PixelRect {
        let x0 = self.int(within.x0, within.x1);
        let y0 = self.int(within.y0, within.y1);
        let x1 = self.int(x0, within.x1) + 1;
        let y1 = self.int(y0, within.y1) + 1;
        rect(x0, y0, x1, y1)
    }
}

/// A one-to-one scrambling of 64 bits.
fn mix(v: u64) -> u64 {
    let v = (v ^ (v >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    v ^ (v >> 31)
}

/// A value that depends on `a`, `b` and their order.
pub fn hash(a: u64, b: u64) -> u64 {
    mix(a.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(17) ^ b.wrapping_add(0x1234_5678_9abc))
}
