// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Exact geometric predicates on integer segments, used to decide where
//! R35 and R36 apply. They are plain geometry (does a segment meet a box,
//! what is the winding number at a point); none of them rasterizes.

use spinext_core::Segment;

/// A segment with i64 end points at some integer scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seg {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
}

impl From<Segment> for Seg {
    fn from(s: Segment) -> Self {
        Self {
            x0: s.x0.into(),
            y0: s.y0.into(),
            x1: s.x1.into(),
            y1: s.y1.into(),
        }
    }
}

/// An axis-aligned box [x0, x1] × [y0, y1] (closed) or (x0, x1) × (y0, y1)
/// (open), at the same scale as the segments it is tested against.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Box2 {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
    pub open: bool,
}

/// A bound num / den on the parameter t, den > 0, with whether it is
/// strict.
#[derive(Clone, Copy)]
struct Bound {
    num: i128,
    den: i128,
    strict: bool,
}

fn cmp(a: Bound, b: Bound) -> std::cmp::Ordering {
    (a.num * b.den).cmp(&(b.num * a.den))
}

/// True when the segment, as a closed set, meets the box.
pub(crate) fn meets(s: Seg, b: Box2) -> bool {
    let mut lo = Bound {
        num: 0,
        den: 1,
        strict: false,
    };
    let mut hi = Bound {
        num: 1,
        den: 1,
        strict: false,
    };
    for (a, d, l, h) in [
        (s.x0, s.x1 - s.x0, b.x0, b.x1),
        (s.y0, s.y1 - s.y0, b.y0, b.y1),
    ] {
        let (a, d, l, h) = (i128::from(a), i128::from(d), i128::from(l), i128::from(h));
        if d == 0 {
            let inside = if b.open {
                l < a && a < h
            } else {
                l <= a && a <= h
            };
            if !inside {
                return false;
            }
            continue;
        }
        // l (<) a + t·d (<) h, solved for t.
        let (new_lo, new_hi) = if d > 0 {
            ((l - a, d), (h - a, d))
        } else {
            ((a - h, -d), (a - l, -d))
        };
        let new_lo = Bound {
            num: new_lo.0,
            den: new_lo.1,
            strict: b.open,
        };
        let new_hi = Bound {
            num: new_hi.0,
            den: new_hi.1,
            strict: b.open,
        };
        match cmp(new_lo, lo) {
            std::cmp::Ordering::Greater => lo = new_lo,
            std::cmp::Ordering::Equal => lo.strict |= new_lo.strict,
            std::cmp::Ordering::Less => {}
        }
        match cmp(new_hi, hi) {
            std::cmp::Ordering::Less => hi = new_hi,
            std::cmp::Ordering::Equal => hi.strict |= new_hi.strict,
            std::cmp::Ordering::Greater => {}
        }
    }
    match cmp(lo, hi) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Equal => !(lo.strict || hi.strict),
        std::cmp::Ordering::Greater => false,
    }
}

/// The winding number (R34) of the segments at point (px, py), which must
/// not lie on any segment: the sum over segments crossing the horizontal
/// line through the point strictly to its left of +1 for a segment going
/// down and −1 for one going up. A segment counts as crossing when the
/// line's y lies in [min y, max y) of the segment.
pub(crate) fn winding(segs: &[Seg], px: i64, py: i64) -> i64 {
    let mut w = 0;
    for s in segs {
        let (lo, hi) = (s.y0.min(s.y1), s.y0.max(s.y1));
        if s.y0 == s.y1 || py < lo || py >= hi {
            continue;
        }
        // x at py is x0 + (py − y0)(x1 − x0)/(y1 − y0); test x < px.
        let dy = i128::from(s.y1 - s.y0);
        let lhs = i128::from(s.x0 - px) * dy + i128::from(py - s.y0) * i128::from(s.x1 - s.x0);
        let left = if dy > 0 { lhs < 0 } else { lhs > 0 };
        if left {
            w += if s.y1 > s.y0 { 1 } else { -1 };
        }
    }
    w
}

/// The bounding box (min x, min y, max x, max y) of the segments' end
/// points, or `None` when there are none.
pub(crate) fn bounds(segs: &[Seg]) -> Option<(i64, i64, i64, i64)> {
    let mut it = segs.iter();
    let first = it.next()?;
    let mut b = (
        first.x0.min(first.x1),
        first.y0.min(first.y1),
        first.x0.max(first.x1),
        first.y0.max(first.y1),
    );
    for s in it {
        b.0 = b.0.min(s.x0.min(s.x1));
        b.1 = b.1.min(s.y0.min(s.y1));
        b.2 = b.2.max(s.x0.max(s.x1));
        b.3 = b.3.max(s.y0.max(s.y1));
    }
    Some(b)
}

/// True when (x, y) lies in the closed box.
pub(crate) fn point_in(x: i64, y: i64, b: Box2) -> bool {
    b.x0 <= x && x <= b.x1 && b.y0 <= y && y <= b.y1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(x0: i64, y0: i64, x1: i64, y1: i64) -> Seg {
        Seg { x0, y0, x1, y1 }
    }

    fn open_pixel(i: i64, j: i64) -> Box2 {
        const SUB: i64 = spinext_core::limits::SUBPIXELS_PER_PIXEL as i64;
        Box2 {
            x0: SUB * i,
            y0: SUB * j,
            x1: SUB * i + SUB,
            y1: SUB * j + SUB,
            open: true,
        }
    }

    fn closed_pixel(i: i64, j: i64) -> Box2 {
        Box2 {
            open: false,
            ..open_pixel(i, j)
        }
    }

    #[test]
    fn segment_on_pixel_edge_meets_closed_not_open() {
        let s = seg(32, 0, 32, 64);
        assert!(!meets(s, open_pixel(0, 0)));
        assert!(!meets(s, open_pixel(1, 0)));
        assert!(meets(s, closed_pixel(0, 0)));
        assert!(meets(s, closed_pixel(1, 1)));
    }

    #[test]
    fn diagonal_through_corner() {
        let s = seg(0, 0, 64, 64);
        assert!(meets(s, open_pixel(0, 0)));
        assert!(meets(s, open_pixel(1, 1)));
        assert!(!meets(s, open_pixel(1, 0)));
        assert!(!meets(s, open_pixel(0, 1)));
        // The corner (32, 32) is in the closed squares of all four.
        assert!(meets(s, closed_pixel(1, 0)));
        assert!(meets(s, closed_pixel(0, 1)));
    }

    #[test]
    fn segment_ending_at_box_edge() {
        let s = seg(0, 16, 32, 16);
        assert!(meets(s, open_pixel(0, 0)));
        assert!(!meets(s, open_pixel(1, 0)));
        assert!(meets(s, closed_pixel(1, 0)));
        assert!(!meets(seg(0, 16, 31, 16), closed_pixel(1, 0)));
    }

    #[test]
    fn winding_of_clockwise_rectangle() {
        // Example 9.1: clockwise on screen, winding −1 inside.
        let r = [
            seg(32, 32, 96, 32),
            seg(96, 32, 96, 64),
            seg(96, 64, 32, 64),
            seg(32, 64, 32, 32),
        ];
        assert_eq!(winding(&r, 48, 48), -1);
        assert_eq!(winding(&r, 16, 48), 0);
        assert_eq!(winding(&r, 112, 48), 0);
        assert_eq!(winding(&r, 48, 16), 0);
        assert_eq!(bounds(&r), Some((32, 32, 96, 64)));
    }
}
