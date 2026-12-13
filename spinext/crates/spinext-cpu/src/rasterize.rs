// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rasterization (SPEC section 4): from prepared segments to the raster
//! value of R29.

use core::cmp::Ordering;

use spinext_core::limits::SUBPIXELS_PER_PIXEL;
use spinext_core::{RasterValue, Segment};

use crate::arith::{floor_div, rhu};

/// Subpixels per pixel (R2), widened for the i64 arithmetic below.
const SUB: i64 = SUBPIXELS_PER_PIXEL as i64;

/// A cut point of a segment (R24) with its parameter t = num / den,
/// den > 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cut {
    num: i64,
    den: i64,
    x: i64,
    y: i64,
}

impl Cut {
    /// Orders two cuts of one segment by parameter, exactly: a/b against
    /// c/d with b, d > 0 is a·d against c·b (R25). Numerators and
    /// denominators are at most 2^21, so the products fit in i64.
    fn cmp_param(&self, other: &Cut) -> Ordering {
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// The multiples of 32 strictly between `from` and `to`, in the order met
/// going from `from` to `to` (R24).
fn grid_lines_between(from: i64, to: i64) -> impl Iterator<Item = i64> {
    let (step, first) = if to > from {
        // Smallest multiple of 32 greater than `from`.
        (SUB, SUB * (floor_div(from, SUB) + 1))
    } else {
        // Largest multiple of 32 less than `from`.
        (-SUB, SUB * floor_div(from - 1, SUB))
    };
    let mut v = first;
    core::iter::from_fn(move || {
        let inside = if step > 0 { v < to } else { v > to };
        if inside {
            let out = v;
            v += step;
            Some(out)
        } else {
            None
        }
    })
}

/// R24: the row cuts of a non-horizontal segment, in increasing parameter.
fn row_cuts(s: &Segment) -> impl Iterator<Item = Cut> {
    let (x0, y0, x1, y1) = (
        i64::from(s.x0),
        i64::from(s.y0),
        i64::from(s.x1),
        i64::from(s.y1),
    );
    let dy = y1 - y0;
    let sign = dy.signum();
    grid_lines_between(y0, y1).map(move |yy| Cut {
        // t = (Y − y0) / (y1 − y0), with the sign moved to the numerator.
        num: (yy - y0) * sign,
        den: dy.abs(),
        // R24: x = rhu(x0·(y1 − Y) + x1·(Y − y0), y1 − y0).
        x: rhu(x0 * (y1 - yy) + x1 * (yy - y0), dy),
        y: yy,
    })
}

/// R24: the column cuts of a segment, in increasing parameter. None when
/// x0 = x1.
fn column_cuts(s: &Segment) -> impl Iterator<Item = Cut> {
    let (x0, y0, x1, y1) = (
        i64::from(s.x0),
        i64::from(s.y0),
        i64::from(s.x1),
        i64::from(s.y1),
    );
    let dx = x1 - x0;
    let sign = dx.signum();
    // With x0 = x1 there is no multiple of 32 strictly between them.
    grid_lines_between(x0, x1).map(move |xx| Cut {
        // t = (X − x0) / (x1 − x0), with the sign moved to the numerator.
        num: (xx - x0) * sign,
        den: dx.abs(),
        x: xx,
        // R24: y = rhu(y0·(x1 − X) + y1·(X − x0), x1 − x0).
        y: rhu(y0 * (x1 - xx) + y1 * (xx - x0), dx),
    })
}

/// R24, R25: the points q_0, ..., q_{m+1} of a non-horizontal segment:
/// its start, its cut points ordered by parameter, and its end. A row cut
/// and a column cut with equal parameter are the lattice point (X, Y),
/// counted once.
fn piece_points(s: &Segment) -> Vec<(i64, i64)> {
    let mut points = vec![(i64::from(s.x0), i64::from(s.y0))];
    let mut rows = row_cuts(s).peekable();
    let mut cols = column_cuts(s).peekable();
    loop {
        let point = match (rows.peek().copied(), cols.peek().copied()) {
            (None, None) => break,
            (Some(r), None) => {
                rows.next();
                (r.x, r.y)
            }
            (None, Some(c)) => {
                cols.next();
                (c.x, c.y)
            }
            (Some(r), Some(c)) => match r.cmp_param(&c) {
                Ordering::Less => {
                    rows.next();
                    (r.x, r.y)
                }
                Ordering::Greater => {
                    cols.next();
                    (c.x, c.y)
                }
                Ordering::Equal => {
                    // R24: the same lattice point, exact in both
                    // coordinates: X from the column cut, Y from the row.
                    rows.next();
                    cols.next();
                    (c.x, r.y)
                }
            },
        };
        points.push(point);
    }
    points.push((i64::from(s.x1), i64::from(s.y1)));
    points
}

/// R26: the contribution (px, py, cover, area) of the piece
/// (xa, ya) → (xb, yb), or `None` when ya = yb.
fn piece_contribution((xa, ya): (i64, i64), (xb, yb): (i64, i64)) -> Option<(i64, i64, i64, i64)> {
    if ya == yb {
        return None;
    }
    // R26: px = ⌊(xa + xb) / 64⌋, py = ⌊(ya + yb) / 64⌋.
    let px = floor_div(xa + xb, 2 * SUB);
    let py = floor_div(ya + yb, 2 * SUB);
    // R26: la = xa − 32·px, lb = xb − 32·px.
    let la = xa - SUB * px;
    let lb = xb - SUB * px;
    debug_assert!((0..=SUB).contains(&la) && (0..=SUB).contains(&lb) && la + lb <= 63);
    // R28: the piece stays within its row.
    debug_assert!((SUB * py..=SUB * py + SUB).contains(&ya));
    debug_assert!((SUB * py..=SUB * py + SUB).contains(&yb));
    // R26: cover = yb − ya, area = cover·(la + lb).
    let cover = yb - ya;
    let area = cover * (la + lb);
    Some((px, py, cover, area))
}

/// R23 to R27: adds the contributions of every piece of `s` to `value`.
/// Returns the number of pieces (R25), those with ya = yb included; a
/// horizontal segment has none.
fn add_segment(value: &mut RasterValue, s: &Segment) -> u64 {
    // R23: a horizontal segment contributes nothing.
    if s.y0 == s.y1 {
        return 0;
    }
    let points = piece_points(s);
    // R25: pieces q_k → q_{k+1}; R27: the segment's contribution is their
    // sum.
    for pair in points.windows(2) {
        if let Some((px, py, cover, area)) = piece_contribution(pair[0], pair[1]) {
            // Within R7 every pixel index is at most 2^15 in magnitude.
            let (i, j) = (to_i32(px), to_i32(py));
            value.add(i, j, cover, area);
        }
    }
    (points.len() - 1) as u64
}

fn to_i32(v: i64) -> i32 {
    i32::try_from(v).expect("pixel index within R7 fits in i32")
}

/// R29: the raster value of a list of prepared segments, with the number
/// of pieces (R25) over all segments, which `COUNTERS.md` counts.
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
