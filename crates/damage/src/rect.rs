// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`PixelRect`]: axis-aligned rectangles in integer device pixels.

/// An axis-aligned rectangle in integer device pixels.
///
/// Half-open on both axes: covers `x0 <= x < x1` and `y0 <= y < y1`, so the
/// rect is empty iff `x1 <= x0 || y1 <= y0`. Damage is a *framebuffer*
/// concept, hence integer device pixels; scene-space bounds are converted at
/// the crate boundary by conservative outward rounding. Coordinates are
/// signed so intermediate math (offsets, conservative expansion at target
/// edges) cannot underflow; rects are clamped to target bounds at the point
/// of use ([`Damage::iter_clamped`](crate::Damage::iter_clamped)), not at
/// construction. (design/001)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelRect {
    /// Left edge (inclusive).
    pub x0: i32,
    /// Top edge (inclusive).
    pub y0: i32,
    /// Right edge (exclusive).
    pub x1: i32,
    /// Bottom edge (exclusive).
    pub y1: i32,
}

impl PixelRect {
    /// A canonical empty rect. (Any rect with `x1 <= x0 || y1 <= y0` is
    /// equally empty; this is merely a convenient one.)
    pub const EMPTY: Self = Self::new(0, 0, 0, 0);

    /// Creates a rect from its edges. Inverted edges yield an empty rect.
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// True iff this rect covers no pixels.
    pub const fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// Width in pixels; 0 if empty. `i64` because the full `i32` coordinate
    /// range spans more than `i32::MAX` pixels.
    pub const fn width(self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.x1 as i64 - self.x0 as i64
        }
    }

    /// Height in pixels; 0 if empty.
    pub const fn height(self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.y1 as i64 - self.y0 as i64
        }
    }

    /// Covered area in pixels.
    pub const fn area(self) -> u64 {
        (self.width() as u64) * (self.height() as u64)
    }

    /// The smallest rect containing both `self` and `other` (bounding box).
    /// Empty rects are the identity: their coordinates don't leak into the
    /// result.
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self::new(
            self.x0.min(other.x0),
            self.y0.min(other.y0),
            self.x1.max(other.x1),
            self.y1.max(other.y1),
        )
    }

    /// The intersection of `self` and `other`; may be empty.
    pub fn intersection(self, other: Self) -> Self {
        Self::new(
            self.x0.max(other.x0),
            self.y0.max(other.y0),
            self.x1.min(other.x1),
            self.y1.min(other.y1),
        )
    }

    /// True iff the rects share at least one pixel.
    pub fn intersects(self, other: Self) -> bool {
        !self.intersection(other).is_empty()
    }

    /// True iff every pixel of `other` lies within `self`. An empty `other`
    /// is contained in anything.
    pub fn contains(self, other: Self) -> bool {
        other.is_empty()
            || (self.x0 <= other.x0
                && self.y0 <= other.y0
                && other.x1 <= self.x1
                && other.y1 <= self.y1)
    }

    /// `self` clamped to `target_bounds`, the operation applied at the
    /// blit/render boundary. Identical to [`intersection`](Self::intersection).
    pub fn clamped_to(self, target_bounds: Self) -> Self {
        self.intersection(target_bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emptiness() {
        assert!(PixelRect::EMPTY.is_empty());
        assert!(PixelRect::new(5, 5, 5, 10).is_empty());
        assert!(PixelRect::new(5, 5, 10, 5).is_empty());
        assert!(PixelRect::new(10, 0, 5, 5).is_empty());
        assert!(!PixelRect::new(0, 0, 1, 1).is_empty());
        assert_eq!(PixelRect::EMPTY.area(), 0);
    }

    #[test]
    fn area_extremes() {
        let full = PixelRect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        let dim = u32::MAX as u64; // 2^32 − 1 pixels per axis
        assert_eq!(full.width() as u64, dim);
        assert_eq!(full.area(), dim * dim);
    }

    #[test]
    fn union_empty_is_identity() {
        let r = PixelRect::new(10, 10, 20, 20);
        // A non-canonical empty rect's coordinates must not leak.
        let weird_empty = PixelRect::new(1000, 1000, 1000, 2000);
        assert_eq!(r.union(weird_empty), r);
        assert_eq!(weird_empty.union(r), r);
        assert_eq!(PixelRect::EMPTY.union(PixelRect::EMPTY), PixelRect::EMPTY);
    }

    #[test]
    fn union_is_bounding_box() {
        let a = PixelRect::new(0, 0, 10, 10);
        let b = PixelRect::new(20, 5, 30, 15);
        assert_eq!(a.union(b), PixelRect::new(0, 0, 30, 15));
    }

    #[test]
    fn intersection_and_contains() {
        let a = PixelRect::new(0, 0, 10, 10);
        let b = PixelRect::new(5, 5, 15, 15);
        assert_eq!(a.intersection(b), PixelRect::new(5, 5, 10, 10));
        assert!(a.intersects(b));
        // Half-open: rects that merely touch don't intersect.
        assert!(!a.intersects(PixelRect::new(10, 0, 20, 10)));
        assert!(a.contains(PixelRect::new(2, 2, 8, 8)));
        assert!(!a.contains(b));
        assert!(a.contains(PixelRect::EMPTY));
        assert!(!PixelRect::EMPTY.contains(a));
    }

    #[test]
    fn clamped_to() {
        let target_bounds = PixelRect::new(0, 0, 64, 64);
        assert_eq!(
            PixelRect::new(-10, -10, 10, 10).clamped_to(target_bounds),
            PixelRect::new(0, 0, 10, 10)
        );
        assert!(
            PixelRect::new(100, 100, 200, 200)
                .clamped_to(target_bounds)
                .is_empty()
        );
    }
}
