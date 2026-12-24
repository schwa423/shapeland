// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What this crate needs of rects beyond [`PixelRect`]: moving, growing and
//! rounding that saturate at the ends of `i32`, and exact sets of cells.

use shapeland_damage::PixelRect;

/// The rect of these edges (x0, y0, x1, y1), each clamped to `i32`.
pub(crate) fn clamped(edges: [i64; 4]) -> PixelRect {
    let [x0, y0, x1, y1] = edges.map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
    PixelRect::new(x0, y0, x1, y1)
}

/// `r` moved from coordinates of the target to coordinates from `origin`.
pub(crate) fn from_origin(r: PixelRect, origin: [i32; 2]) -> PixelRect {
    let [x, y] = origin.map(i64::from);
    clamped([
        i64::from(r.x0) - x,
        i64::from(r.y0) - y,
        i64::from(r.x1) - x,
        i64::from(r.y1) - y,
    ])
}

/// `r` moved back from coordinates from `origin` to those of the target.
pub(crate) fn onto_target(r: PixelRect, origin: [i32; 2]) -> PixelRect {
    let [x, y] = origin.map(i64::from);
    clamped([
        i64::from(r.x0) + x,
        i64::from(r.y0) + y,
        i64::from(r.x1) + x,
        i64::from(r.y1) + y,
    ])
}

/// `r` grown by `by` on both sides of each axis. An empty rect stays empty.
pub(crate) fn grown(r: PixelRect, by: [u32; 2]) -> PixelRect {
    if r.is_empty() {
        return PixelRect::EMPTY;
    }
    let [x, y] = by.map(i64::from);
    clamped([
        i64::from(r.x0) - x,
        i64::from(r.y0) - y,
        i64::from(r.x1) + x,
        i64::from(r.y1) + y,
    ])
}

/// The pixels that a box (x0, y0, x1, y1) touches; none if it is empty.
pub(crate) fn rounded_out([x0, y0, x1, y1]: [f64; 4]) -> PixelRect {
    if x0 >= x1 || y0 >= y1 {
        return PixelRect::EMPTY;
    }
    // `as` clamps to `i32`.
    PixelRect::new(
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
    )
}

/// A set of cells (pixels or texels), as rects of which no two overlap and
/// none is empty.
#[derive(Clone, Debug, Default)]
pub struct Region(Vec<PixelRect>);

impl Region {
    /// The cells of one rect.
    pub fn of(rect: PixelRect) -> Self {
        let mut region = Self::default();
        region.add(rect);
        region
    }

    /// Its rects.
    pub fn rects(&self) -> &[PixelRect] {
        &self.0
    }

    /// Its rects.
    pub fn into_rects(self) -> Vec<PixelRect> {
        self.0
    }

    /// How many cells there are.
    pub(crate) fn area(&self) -> u64 {
        self.0.iter().map(|r| r.area()).sum()
    }

    /// Adds the cells of `rect`.
    pub fn add(&mut self, rect: PixelRect) {
        if self.0.iter().any(|r| r.contains(rect)) || rect.is_empty() {
            return;
        }
        self.remove(rect);
        self.0.push(rect);
    }

    /// Removes the cells of `rect`.
    pub fn remove(&mut self, rect: PixelRect) {
        self.0 = self.0.iter().flat_map(|r| without(*r, rect)).collect();
    }

    /// Keeps the list short: over `most` rects, the region becomes the one
    /// rect that holds them all, which may hold more cells.
    pub(crate) fn coarsen(&mut self, most: usize) {
        if self.0.len() > most {
            let all = self.0.iter().fold(PixelRect::EMPTY, |all, r| all.union(*r));
            self.0 = vec![all];
        }
    }

    /// Removes the cells in `rect` and returns them.
    pub(crate) fn take(&mut self, rect: PixelRect) -> Vec<PixelRect> {
        let taken = self.0.iter().map(|r| r.intersection(rect));
        let taken = taken.filter(|r| !r.is_empty()).collect();
        self.remove(rect);
        taken
    }
}

/// The cells of `r` that are not in `cut`: what is above it and below it at
/// full width, then what is left and right of it.
fn without(r: PixelRect, cut: PixelRect) -> impl Iterator<Item = PixelRect> {
    let both = r.intersection(cut);
    let parts = if both.is_empty() {
        [r, PixelRect::EMPTY, PixelRect::EMPTY, PixelRect::EMPTY]
    } else {
        [
            PixelRect::new(r.x0, r.y0, r.x1, both.y0),
            PixelRect::new(r.x0, both.y1, r.x1, r.y1),
            PixelRect::new(r.x0, both.y0, both.x0, both.y1),
            PixelRect::new(both.x1, both.y0, r.x1, both.y1),
        ]
    };
    parts.into_iter().filter(|p| !p.is_empty())
}
