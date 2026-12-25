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
mod hand_cases;

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_testkit::rng::Rng;

    /// The contributions of one segment's band pieces, by row and then by
    /// column, as (i, j, cover, area).
    fn contributions(s: Segment) -> Vec<(i64, i64, i64, i64)> {
        band_pieces(&s)
            .flat_map(|b| b.contributions().map(move |(i, c, a)| (i, b.j, c, a)))
            .collect()
    }

    /// The band pieces of one segment as (j, s, xa, ya, xb, yb).
    fn bands(s: Segment) -> Vec<(i64, i64, i64, i64, i64, i64)> {
        band_pieces(&s)
            .map(|b| (b.j, b.s, b.xa, b.ya, b.xb, b.yb))
            .collect()
    }

    #[test]
    fn r23_horizontal_segments_contribute_nothing() {
        assert!(raster_value(&[Segment::new(32, 32, 96, 32)]).is_empty());
        assert!(raster_value(&[Segment::new(-100, 7, 300, 7)]).is_empty());
        assert!(bands(Segment::new(32, 32, 96, 32)).is_empty());
        assert!(bands(Segment::new(300, 7, -100, 7)).is_empty());
    }

    #[test]
    fn r24_a_band_piece_for_every_row_entered() {
        // (Y, ya, yb) of every multiple of 32, Y, with Y < y1 and
        // Y + 32 > y0, whichever way the segment runs.
        let rows = |y0: i32, y1: i32| -> Vec<(i64, i64, i64)> {
            let down: Vec<_> = band_pieces(&Segment::new(5, y0, 9, y1)).collect();
            let up: Vec<_> = band_pieces(&Segment::new(9, y1, 5, y0)).collect();
            assert!(down.iter().all(|b| b.s == 1) && up.iter().all(|b| b.s == -1));
            let of = |b: &BandPiece| (32 * b.j, b.ya, b.yb);
            let down: Vec<_> = down.iter().map(of).collect();
            assert_eq!(down, up.iter().map(of).collect::<Vec<_>>());
            down
        };
        // From row line to row line: no row on either side.
        assert_eq!(rows(32, 64), vec![(32, 32, 64)]);
        assert_eq!(rows(-64, -32), vec![(-64, -64, -32)]);
        assert_eq!(rows(8, 58), vec![(0, 8, 32), (32, 32, 58)]);
        assert_eq!(
            rows(-1, 65),
            vec![(-32, -1, 0), (0, 0, 32), (32, 32, 64), (64, 64, 65)]
        );
        assert_eq!(
            rows(-97, -32),
            vec![(-128, -97, -96), (-96, -96, -64), (-64, -64, -32)]
        );
        assert_eq!(rows(31, 32), vec![(0, 31, 32)]);
        assert_eq!(rows(32, 33), vec![(32, 32, 33)]);
    }

    #[test]
    fn r24_example_9_2_band_pieces() {
        let s = Segment::new(16, 8, 147, 58);
        assert_eq!(
            bands(s),
            vec![(0, 1, 16, 8, 79, 32), (1, 1, 79, 32, 147, 58)]
        );
        // The reversed segment has the same lines with the other sign (P4).
        assert_eq!(
            bands(s.reversed()),
            vec![(0, -1, 16, 8, 79, 32), (1, -1, 79, 32, 147, 58)]
        );
    }

    #[test]
    fn r24_ties_round_toward_positive_infinity() {
        // The cut at y = 32 halves the segment, and dx = ±1 or ±3 leaves a
        // half. Up is up for both signs of dx, of x and of the direction.
        for (x0, x1, cut) in [
            (0, 1, 1),
            (0, -1, 0),
            (1, 0, 1),
            (-1, 0, 0),
            (10, 13, 12),
            (13, 10, 12),
            (-13, -10, -11),
            (-10, -13, -11),
        ] {
            let s = Segment::new(x0, 16, x1, 48);
            let (x0, x1) = (i64::from(x0), i64::from(x1));
            assert_eq!(
                bands(s),
                vec![(0, 1, x0, 16, cut, 32), (1, 1, cut, 32, x1, 48)]
            );
            assert_eq!(
                bands(s.reversed()),
                vec![(0, -1, x0, 16, cut, 32), (1, -1, cut, 32, x1, 48)]
            );
        }
    }

    #[test]
    fn r26_a_diagonal_through_a_lattice_point() {
        // (32, 32) is a row cut; neither band piece crosses the column
        // line through it, so each gives one pixel h·(la + lb).
        let s = Segment::new(16, 16, 48, 48);
        assert_eq!(
            bands(s),
            vec![(0, 1, 16, 16, 32, 32), (1, 1, 32, 32, 48, 48)]
        );
        assert_eq!(
            contributions(s),
            vec![(0, 0, 16, 16 * 48), (1, 1, 16, 16 * 16)]
        );
        let s = Segment::new(48, 16, 16, 48);
        assert_eq!(
            bands(s),
            vec![(0, 1, 48, 16, 32, 32), (1, 1, 32, 32, 16, 48)]
        );
        assert_eq!(
            contributions(s),
            vec![(1, 0, 16, 16 * 16), (0, 1, 16, 16 * 48)]
        );
    }

    #[test]
    fn r25_example_9_2_k() {
        let k = |b: &BandPiece, cs: &[i64]| cs.iter().map(|&c| b.k(c)).collect::<Vec<_>>();
        let b: Vec<_> = band_pieces(&Segment::new(16, 8, 147, 58)).collect();
        assert_eq!(k(&b[0], &[0, 32, 64, 96]), vec![0, 97, 877, 2328]);
        assert_eq!(k(&b[1], &[64, 96, 128, 160]), vec![0, 110, 918, 2444]);
    }

    #[test]
    fn r25_k_is_the_exact_doubled_area_rounded_down() {
        // The area is in rationals over w: h·(c − xl)² / w inside the span,
        // and an integer outside it, where K must equal it.
        let mut rng = Rng::new(0x5EED_0306);
        let mut rounded = 0;
        for _ in 0..4000 {
            let b = band_piece(&mut rng);
            let (h, xl, xr, w) = (
                b.yb - b.ya,
                b.xa.min(b.xb),
                b.xa.max(b.xb),
                b.xa.abs_diff(b.xb),
            );
            let w = w as i64;
            let mut before = 0;
            for c in (floor_div(xl, 32) - 1)..=(floor_div(xr, 32) + 2) {
                let c = 32 * c;
                let k = b.k(c);
                if c <= xl {
                    assert_eq!(k, 0, "{b:?} at {c}");
                } else if c >= xr {
                    assert_eq!(k, h * w + 2 * h * (c - xr), "{b:?} at {c}");
                } else {
                    let rest = h * (c - xl) * (c - xl) - k * w;
                    assert!((0..w).contains(&rest), "{b:?} at {c}: K = {k}");
                    rounded += i64::from(rest != 0);
                }
                assert!(k >= before, "{b:?}: K falls at {c}");
                before = k;
            }
        }
        assert!(rounded > 10_000, "only {rounded} values were rounded");
    }

    #[test]
    fn r26_example_9_2_contributions() {
        assert_eq!(
            contributions(Segment::new(16, 8, 147, 58)),
            vec![
                (0, 0, 24, 1439),
                (1, 0, 0, 756),
                (2, 0, 0, 85),
                (2, 1, 26, 1554),
                (3, 1, 0, 856),
                (4, 1, 0, 138),
            ]
        );
        assert_eq!(
            contributions(Segment::new(16, 58, 16, 8)),
            vec![(0, 0, -24, -768), (0, 1, -26, -832)]
        );
    }

    #[test]
    fn r26_vertical_piece_on_left_edge() {
        // Example 9.1: a vertical band piece on x = 96 has p = r = 3 and
        // T(3) = 64·h, so it is placed in pixel 3 with area 0.
        assert_eq!(
            contributions(Segment::new(96, 32, 96, 64)),
            vec![(3, 1, 32, 0)]
        );
        assert_eq!(
            contributions(Segment::new(32, 64, 32, 32)),
            vec![(1, 1, -32, 0)]
        );
        // On a negative edge too.
        assert_eq!(
            contributions(Segment::new(-32, 0, -32, 32)),
            vec![(-1, 0, 32, 0)]
        );
        // A vertical band piece in a pixel's middle.
        assert_eq!(
            contributions(Segment::new(112, 0, 112, 32)),
            vec![(3, 0, 32, 1024)]
        );
    }

    #[test]
    fn r26_q_at_the_edge_of_its_inequality() {
        // xl = 0 and i = 1: 64·32 + 1024 = 3072. T(0) = ⌊h·1024 / w⌋ = 0
        // in all four, so q is the least i with 64·32·i + 1024 ≥ ⌈w / h⌉.
        let first = |w: i32, h: i32| {
            let c = contributions(Segment::new(0, 0, w, h));
            c.into_iter().take(2).collect::<Vec<_>>()
        };
        // ⌈w / h⌉ = 3072: q = 1. K(64) = ⌊4096 / 3072⌋ = 1 and
        // K(96) = ⌊9216 / 3072⌋ = 3, so T(1) = 1 and T(2) = 2.
        assert_eq!(first(3072, 1), vec![(1, 0, 1, 63), (2, 0, 0, 62)]);
        // ⌈w / h⌉ = 3073: q = 2. K(64) = 1 and K(96) = ⌊9216 / 3073⌋ = 2:
        // T(1) = 1, before q, gives area −1.
        assert_eq!(first(3073, 1), vec![(1, 0, 0, -1), (2, 0, 1, 63)]);
        // h = 2: w = 6144 is 3072 exactly, and 6145 / 2 = 3072.5 rounds up
        // to 3073. K(64) = 1 in both; K(96) = ⌊18432 / 6144⌋ = 3, and
        // ⌊18432 / 6145⌋ = 2. 64·h = 128.
        assert_eq!(first(6144, 2), vec![(1, 0, 2, 127), (2, 0, 0, 126)]);
        assert_eq!(first(6145, 2), vec![(1, 0, 0, -1), (2, 0, 2, 127)]);
    }

    #[test]
    fn r26_contributions_of_random_band_pieces() {
        // What R26 says of a band piece's pairs, whatever its shape: one
        // cover, s·h, in the column q of the text; areas in range, and
        // within 1 of 0 before q; nothing outside columns p to r − 1 (or p,
        // where p = r); no pair (0, 0); and 64·(covers up to i) − area =
        // s·T(i) in every column (R31), also in those with no pair.
        let mut rng = Rng::new(0x5EED_0307);
        let (mut late, mut before_q, mut dropped) = (0, 0, 0);
        for _ in 0..4000 {
            let b = band_piece(&mut rng);
            let (h, xl, xr) = (b.yb - b.ya, b.xa.min(b.xb), b.xa.max(b.xb));
            let (p, r) = (xl.div_euclid(32), (xr + 31).div_euclid(32));
            let t = |i: i64| b.k(32 * i + 32) - b.k(32 * i);
            let q = if t(p) != 0 {
                p
            } else {
                // 64·(32·i − xl) + 1024 ≥ w / h, times h.
                (p + 1..)
                    .find(|i| h * (64 * (32 * i - xl) + 1024) >= xr - xl)
                    .expect("the left side grows with i")
            };
            assert!(q <= p.max(r - 1), "{b:?}: q = {q}");
            late += i64::from(q > p);
            let pairs: Vec<_> = b.contributions().collect();
            assert!(!pairs.contains(&(q, 0, 0)));
            let last = if p == r { p } else { r - 1 };
            let mut cover = 0;
            let mut found = pairs.iter().copied().peekable();
            for i in p - 2..=r + 2 {
                let (_, c, a) = found.next_if(|f| f.0 == i).unwrap_or((i, 0, 0));
                assert_eq!(c, if i == q { b.s * h } else { 0 }, "{b:?} at {i}");
                assert!(a.abs() <= if i < q { 1 } else { 2047 }, "{b:?} at {i}: {a}");
                cover += c;
                assert_eq!(64 * cover - a, b.s * t(i), "{b:?} at {i}");
                if (c, a) != (0, 0) {
                    assert!((p..=last).contains(&i), "{b:?} at {i}");
                    before_q += i64::from(i < q);
                } else if (p..=last).contains(&i) {
                    dropped += 1;
                }
            }
            assert_eq!(found.next(), None, "{b:?}: a pair out of order");
            assert!(pairs.iter().all(|&(_, c, a)| (c, a) != (0, 0)), "{b:?}");
        }
        // The cases that matter were met: q right of p, an area before q,
        // and a column of the span whose pair is (0, 0).
        assert!(
            late > 100 && before_q > 100 && dropped > 100,
            "{late} {before_q} {dropped}"
        );
    }

    #[test]
    fn r27_r29_example_9_2_raster_value() {
        let value = raster_value(&[
            Segment::new(16, 8, 147, 58),
            Segment::new(147, 58, 16, 58),
            Segment::new(16, 58, 16, 8),
        ]);
        let expected: RasterValue = [
            (0, 0, 0, 671),
            (1, 0, 0, 756),
            (2, 0, 0, 85),
            (0, 1, -26, -832),
            (2, 1, 26, 1554),
            (3, 1, 0, 856),
            (4, 1, 0, 138),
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

    /// The one band piece of a random segment within one pixel row: h = 1
    /// to 32, either direction, and a width that is small, or up to 1,000,
    /// or up to 200,000 subpixels.
    fn band_piece(rng: &mut Rng) -> BandPiece {
        let j = coord(rng, 5);
        let ya = rng.range(0, 31) as i32;
        let yb = rng.range(i64::from(ya) + 1, 32) as i32;
        let span = [40, 1000, 200_000][rng.range(0, 2) as usize];
        let xa = coord(rng, 200);
        let s = Segment::new(xa, 32 * j + ya, xa + coord(rng, span), 32 * j + yb);
        let s = if rng.range(0, 1) == 1 {
            s.reversed()
        } else {
            s
        };
        let mut pieces = band_pieces(&s);
        let b = pieces.next().expect("a segment within a row");
        assert_eq!(pieces.next(), None);
        b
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
    fn r24_r28_band_pieces_tile_the_segment_row_by_row() {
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
            let (t, sign) = if s.y0 > s.y1 {
                (s.reversed(), -1)
            } else {
                (s, 1)
            };
            let [x0, y0, x1, y1] = [t.x0, t.y0, t.x1, t.y1].map(i64::from);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let mut at = (x0, y0);
            for b in band_pieces(&s) {
                assert_eq!(b.s, sign, "{s:?}");
                // Each begins where the one before it ended, at the
                // segment's ends or on a row line, and lies in its row.
                assert_eq!((b.xa, b.ya), at, "{s:?}");
                assert!(32 * b.j <= b.ya && b.ya < b.yb && b.yb <= 32 * b.j + 32);
                assert!(b.yb == y1 || b.yb == 32 * b.j + 32, "{s:?}");
                assert!((b.xb - b.xa) * dx >= 0, "{s:?}");
                // The cut is the exact crossing rounded half up: exact − cut
                // is in [−1/2, 1/2).
                let off = 2 * (dx * (b.yb - y0) - (b.xb - x0) * dy);
                assert!((-dy..dy).contains(&off), "{s:?}: {b:?}");
                at = (b.xb, b.yb);
            }
            assert_eq!(at, (x1, y1), "{s:?}");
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
