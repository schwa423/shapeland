// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rasterization (SPEC section 4): from prepared segments to the raster
//! value of R29.

use spinext_core::limits::SUBPIXELS_PER_PIXEL;
use spinext_core::{RasterValue, Segment};

use crate::arith::{floor_div, rhu};

/// Subpixels per pixel (R2), widened for the i64 arithmetic below.
const SUB: i64 = SUBPIXELS_PER_PIXEL as i64;

/// A band piece (R24): the straight line (xa, ya) → (xb, yb), ya < yb, of
/// a segment taken downward, within one pixel row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BandPiece {
    /// The pixel row j.
    j: i64,
    /// The segment's sign s: +1 if it goes down, −1 if it goes up.
    s: i64,
    xa: i64,
    ya: i64,
    xb: i64,
    yb: i64,
}

/// R24: the band pieces of `segment`, by increasing row. R23: none when it
/// is horizontal.
fn band_pieces(segment: &Segment) -> impl Iterator<Item = BandPiece> + use<> {
    // R24: a segment with y0 > y1 is taken as (x1, y1) → (x0, y0), s = −1.
    let (taken, s) = if segment.y0 > segment.y1 {
        (segment.reversed(), -1)
    } else {
        (*segment, 1)
    };
    let (x0, y0) = (i64::from(taken.x0), i64::from(taken.y0));
    let (x1, y1) = (i64::from(taken.x1), i64::from(taken.y1));
    let (dx, dy) = (x1 - x0, y1 - y0);
    // The multiples of 32, Y = 32·j, with Y < y1 and Y + 32 > y0.
    let rows = if dy == 0 {
        0..0
    } else {
        floor_div(y0, SUB)..floor_div(y1 - 1, SUB) + 1
    };
    // R24's x at height y. It gives x0 at y0 and x1 at y1, so the rule's
    // two cases of xa and of xb need no test.
    let x_at = move |y: i64| x0 + rhu(dx * (y - y0), dy);
    rows.map(move |j| {
        let ya = y0.max(SUB * j);
        let yb = y1.min(SUB * j + SUB);
        BandPiece {
            j,
            s,
            xa: x_at(ya),
            ya,
            xb: x_at(yb),
            yb,
        }
    })
}

impl BandPiece {
    /// R24: h = yb − ya, 1 to 32.
    fn h(&self) -> i64 {
        self.yb - self.ya
    }

    /// R24: xl = min(xa, xb).
    fn xl(&self) -> i64 {
        self.xa.min(self.xb)
    }

    /// R24: xr = max(xa, xb).
    fn xr(&self) -> i64 {
        self.xa.max(self.xb)
    }

    /// R24: w = xr − xl.
    fn w(&self) -> i64 {
        self.xr() - self.xl()
    }

    /// R25: K(c), twice the area within the band left of the line x = `c`
    /// and right of the piece, rounded down. Within R7 the product is
    /// below 2^47 (R8), so i64 cannot overflow.
    fn k(&self, c: i64) -> i64 {
        let (h, xl, xr, w) = (self.h(), self.xl(), self.xr(), self.w());
        if c <= xl {
            0
        } else if c >= xr {
            h * w + 2 * h * (c - xr)
        } else {
            floor_div(h * (c - xl) * (c - xl), w)
        }
    }

    /// R26: T(i) = K(32·i + 32) − K(32·i).
    fn t(&self, i: i64) -> i64 {
        self.k(SUB * i + SUB) - self.k(SUB * i)
    }

    /// R26: p = ⌊xl / 32⌋. T(i) = 0 for i < p.
    fn p(&self) -> i64 {
        floor_div(self.xl(), SUB)
    }

    /// R26: r = ⌈xr / 32⌉. T(i) = 64·h for i ≥ r.
    fn r(&self) -> i64 {
        -floor_div(-self.xr(), SUB)
    }

    /// R26: q, the column that gets the piece's cover: p if T(p) ≠ 0,
    /// otherwise the least i > p with 64·(32·i − xl) + 1024 ≥ ⌈w / h⌉.
    fn q(&self) -> i64 {
        let p = self.p();
        if self.t(p) != 0 {
            return p;
        }
        let need = -floor_div(-self.w(), self.h());
        let mut i = p + 1;
        while 2 * SUB * (SUB * i - self.xl()) + 1024 < need {
            i += 1;
        }
        i
    }

    /// R26: the piece's contributions other than (0, 0), as
    /// (i, cover, area) by increasing column i.
    fn contributions(self) -> impl Iterator<Item = (i64, i64, i64)> {
        let (s, h, q) = (self.s, self.h(), self.q());
        // Every pair left of p or right of r is (0, 0).
        (self.p()..=self.r()).filter_map(move |i| {
            let t = self.t(i);
            debug_assert!((0..=2 * SUB * h).contains(&t));
            let cover = if i == q { s * h } else { 0 };
            let area = if i < q { -s * t } else { s * (2 * SUB * h - t) };
            debug_assert!(area.abs() <= 2047);
            (cover != 0 || area != 0).then_some((i, cover, area))
        })
    }
}

/// R27: adds the contributions of every band piece of `segment` to
/// `value`. Returns how many it added, all other than (0, 0).
fn add_segment(value: &mut RasterValue, segment: &Segment) -> u64 {
    let mut count = 0;
    for piece in band_pieces(segment) {
        for (i, cover, area) in piece.contributions() {
            // Within R7 every pixel index is at most 2^15 in magnitude.
            value.add(to_i32(i), to_i32(piece.j), cover, area);
            count += 1;
        }
    }
    count
}

fn to_i32(v: i64) -> i32 {
    i32::try_from(v).expect("pixel index within R7 fits in i32")
}

/// R29: the raster value of a list of prepared segments, with the number
/// of contributions other than (0, 0) over all of them, which
/// `COUNTERS.md` counts as `pieces`.
pub(crate) fn raster_value_and_pieces(segments: &[Segment]) -> (RasterValue, u64) {
    let mut value = RasterValue::new();
    let mut pieces = 0;
    for s in segments {
        pieces += add_segment(&mut value, s);
    }
    (value, pieces)
}

/// R29: the raster value of a list of prepared segments.
#[cfg(test)]
pub(crate) fn raster_value(segments: &[Segment]) -> RasterValue {
    raster_value_and_pieces(segments).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_testkit::rng::Rng;

    /// The contributions of one segment's pieces, in order.
    fn pieces(s: Segment) -> Vec<(i64, i64, i64, i64)> {
        if s.y0 == s.y1 {
            return Vec::new();
        }
        piece_points(&s)
            .windows(2)
            .filter_map(|p| piece_contribution(p[0], p[1]))
            .collect()
    }

    #[test]
    fn r23_horizontal_segments_contribute_nothing() {
        assert!(raster_value(&[Segment::new(32, 32, 96, 32)]).is_empty());
        assert!(raster_value(&[Segment::new(-100, 7, 300, 7)]).is_empty());
    }

    #[test]
    fn r24_grid_lines_strictly_between() {
        let v: Vec<i64> = grid_lines_between(32, 64).collect();
        assert!(v.is_empty());
        let v: Vec<i64> = grid_lines_between(8, 58).collect();
        assert_eq!(v, vec![32]);
        let v: Vec<i64> = grid_lines_between(58, 8).collect();
        assert_eq!(v, vec![32]);
        let v: Vec<i64> = grid_lines_between(-1, 65).collect();
        assert_eq!(v, vec![0, 32, 64]);
        let v: Vec<i64> = grid_lines_between(65, -1).collect();
        assert_eq!(v, vec![64, 32, 0]);
        let v: Vec<i64> = grid_lines_between(-64, -32).collect();
        assert!(v.is_empty());
        let v: Vec<i64> = grid_lines_between(-32, -97).collect();
        assert_eq!(v, vec![-64, -96]);
        let v: Vec<i64> = grid_lines_between(5, 5).collect();
        assert!(v.is_empty());
    }

    #[test]
    fn r24_r25_example_9_2_cut_points() {
        let s = Segment::new(16, 8, 147, 58);
        assert_eq!(
            piece_points(&s),
            vec![
                (16, 8),
                (32, 14),
                (64, 26),
                (79, 32),
                (96, 39),
                (128, 51),
                (147, 58)
            ]
        );
        // The reversed segment has the same points in reverse (P4).
        let mut back = piece_points(&s.reversed());
        back.reverse();
        assert_eq!(back, piece_points(&s));
    }

    #[test]
    fn r24_coincident_cuts_counted_once() {
        // A 45-degree diagonal crosses the lattice point (32, 32): the row
        // cut and the column cut have parameter 1/2 and are one point.
        let s = Segment::new(16, 16, 48, 48);
        assert_eq!(piece_points(&s), vec![(16, 16), (32, 32), (48, 48)]);
        assert_eq!(pieces(s), vec![(0, 0, 16, 16 * 48), (1, 1, 16, 16 * 16)]);
        let s = Segment::new(48, 16, 16, 48);
        assert_eq!(piece_points(&s), vec![(48, 16), (32, 32), (16, 48)]);
    }

    #[test]
    fn r26_example_9_2_pieces() {
        assert_eq!(
            pieces(Segment::new(16, 8, 147, 58)),
            vec![
                (0, 0, 6, 288),
                (1, 0, 12, 384),
                (2, 0, 6, 90),
                (2, 1, 7, 329),
                (3, 1, 12, 384),
                (4, 1, 7, 133),
            ]
        );
        assert_eq!(
            pieces(Segment::new(16, 58, 16, 8)),
            vec![(0, 1, -26, -832), (0, 0, -24, -768)]
        );
    }

    #[test]
    fn r26_vertical_piece_on_left_edge() {
        // Example 9.1: a vertical piece on x = 96 is placed in pixel 3
        // with la = lb = 0.
        assert_eq!(pieces(Segment::new(96, 32, 96, 64)), vec![(3, 1, 32, 0)]);
        assert_eq!(pieces(Segment::new(32, 64, 32, 32)), vec![(1, 1, -32, 0)]);
        // On a negative edge too.
        assert_eq!(pieces(Segment::new(-32, 0, -32, 32)), vec![(-1, 0, 32, 0)]);
        // A vertical piece in a pixel's middle: la = lb = 16.
        assert_eq!(
            pieces(Segment::new(112, 0, 112, 32)),
            vec![(3, 0, 32, 1024)]
        );
    }

    #[test]
    fn r26_horizontal_piece_contributes_nothing() {
        assert_eq!(piece_contribution((0, 32), (20, 32)), None);
    }

    #[test]
    fn r27_r29_example_9_2_raster_value() {
        let value = raster_value(&[
            Segment::new(16, 8, 147, 58),
            Segment::new(147, 58, 16, 58),
            Segment::new(16, 58, 16, 8),
        ]);
        let expected: RasterValue = [
            (0, 0, -18, -480),
            (1, 0, 12, 384),
            (2, 0, 6, 90),
            (0, 1, -26, -832),
            (2, 1, 7, 329),
            (3, 1, 12, 384),
            (4, 1, 7, 133),
        ]
        .into_iter()
        .collect();
        assert_eq!(value, expected);
    }

    #[test]
    fn r29_example_9_1_raster_value() {
        let value = raster_value(&[
            Segment::new(32, 32, 96, 32),
            Segment::new(96, 32, 96, 64),
            Segment::new(96, 64, 32, 64),
            Segment::new(32, 64, 32, 32),
        ]);
        let expected: RasterValue = [(1, 1, -32, 0), (3, 1, 32, 0)].into_iter().collect();
        assert_eq!(value, expected);
    }

    #[test]
    fn r29_example_9_3_raster_value() {
        let value = raster_value(&[
            Segment::new(0, 0, 64, 0),
            Segment::new(64, 0, 64, 32),
            Segment::new(64, 32, 0, 32),
            Segment::new(0, 32, 0, 0),
            Segment::new(48, 0, 112, 0),
            Segment::new(112, 0, 112, 32),
            Segment::new(112, 32, 48, 32),
            Segment::new(48, 32, 48, 0),
        ]);
        let expected: RasterValue = [
            (2, 0, 32, 0),
            (0, 0, -32, 0),
            (3, 0, 32, 1024),
            (1, 0, -32, -1024),
        ]
        .into_iter()
        .collect();
        assert_eq!(value, expected);
    }

    /// A coordinate in -`span`..=`span` subpixels.
    fn coord(rng: &mut Rng, span: i64) -> i32 {
        rng.range(-span, span) as i32
    }

    /// A closed random polygon of `n` vertices within ±`span` subpixels.
    fn polygon(rng: &mut Rng, n: usize, span: i64) -> Vec<Segment> {
        let verts: Vec<(i32, i32)> = (0..n)
            .map(|_| (coord(rng, span), coord(rng, span)))
            .collect();
        (0..n)
            .map(|k| {
                let (a, b) = (verts[k], verts[(k + 1) % n]);
                Segment::new(a.0, a.1, b.0, b.1)
            })
            .filter(|s| (s.x0, s.y0) != (s.x1, s.y1))
            .collect()
    }

    #[test]
    fn r25_pieces_lie_in_one_closed_pixel_and_advance_monotonically() {
        let mut rng = Rng::new(0x5EED_0301);
        for _ in 0..2000 {
            let s = Segment::new(
                coord(&mut rng, 400),
                coord(&mut rng, 400),
                coord(&mut rng, 400),
                coord(&mut rng, 400),
            );
            if s.y0 == s.y1 {
                continue;
            }
            let pts = piece_points(&s);
            for w in pts.windows(2) {
                let ((xa, ya), (xb, yb)) = (w[0], w[1]);
                // Monotone in x and y along the segment.
                assert!((xb - xa) * i64::from(s.x1 - s.x0) >= 0, "{s:?}");
                assert!((yb - ya) * i64::from(s.y1 - s.y0) >= 0, "{s:?}");
                // Both end points in one closed pixel square.
                let (px, py) = (floor_div(xa + xb, 2 * SUB), floor_div(ya + yb, 2 * SUB));
                for (x, y) in [(xa, ya), (xb, yb)] {
                    assert!((SUB * px..=SUB * px + SUB).contains(&x), "{s:?}");
                    assert!((SUB * py..=SUB * py + SUB).contains(&y), "{s:?}");
                }
            }
        }
    }

    #[test]
    fn p1_order_independence() {
        let mut rng = Rng::new(0x5EED_0302);
        for _ in 0..50 {
            let segs = polygon(&mut rng, 7, 300);
            let mut reversed = segs.clone();
            reversed.reverse();
            let mut rotated = segs.clone();
            rotated.rotate_left(3);
            let v = raster_value(&segs);
            assert_eq!(raster_value(&reversed), v);
            assert_eq!(raster_value(&rotated), v);
        }
    }

    #[test]
    fn p2_whole_pixel_translation() {
        let mut rng = Rng::new(0x5EED_0303);
        for _ in 0..50 {
            let segs = polygon(&mut rng, 6, 300);
            let (dx, dy) = (coord(&mut rng, 40), coord(&mut rng, 40));
            let moved: Vec<Segment> = segs.iter().map(|s| s.translated_pixels(dx, dy)).collect();
            assert_eq!(raster_value(&moved), raster_value(&segs).translated(dx, dy));
        }
    }

    #[test]
    fn p3_row_covers_sum_to_zero() {
        let mut rng = Rng::new(0x5EED_0304);
        for _ in 0..50 {
            let segs = polygon(&mut rng, 9, 500);
            let v = raster_value(&segs);
            let mut rows = std::collections::BTreeMap::<i32, i64>::new();
            for (_, j, c, _) in v.iter() {
                *rows.entry(j).or_default() += c;
            }
            assert!(rows.values().all(|&s| s == 0), "{segs:?}");
        }
    }

    #[test]
    fn p4_reversed_segment_negates() {
        let mut rng = Rng::new(0x5EED_0305);
        for _ in 0..500 {
            let s = Segment::new(
                coord(&mut rng, 400),
                coord(&mut rng, 400),
                coord(&mut rng, 400),
                coord(&mut rng, 400),
            );
            let both = raster_value(&[s, s.reversed()]);
            assert!(both.is_empty(), "{s:?}");
        }
    }

    #[test]
    fn extreme_coordinates_do_not_overflow() {
        let m = spinext_core::limits::MAX_PREPARED_COORDINATE;
        let segs = [
            Segment::new(-m, -m, m, m - 1),
            Segment::new(m, m - 1, -m, m),
            Segment::new(-m, m, -m, -m),
        ];
        let v = raster_value(&segs);
        let mut rows = std::collections::BTreeMap::<i32, i64>::new();
        for (_, j, c, _) in v.iter() {
            *rows.entry(j).or_default() += c;
        }
        assert!(rows.values().all(|&s| s == 0));
    }
}
