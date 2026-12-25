// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hand-worked cases of `spinext/reports/rule-i/cases.md`, by its
//! numbers, transcribed from there: the band pieces (R24), the pairs (R26),
//! the raster value (R29), V (R31) and the coverage (R32). They were worked
//! from the text by neither the writer of this crate's rasterizer nor the
//! writer of the prototype that makes the fixtures.

use super::*;
use crate::coverage;
use spinext_core::FillRule;

/// A band piece as (j, s, xa, ya, xb, yb).
type Band = (i64, i64, i64, i64, i64, i64);
/// A contribution as (i, j, cover, area).
type Pair = (i64, i64, i64, i64);

fn segment(s: [i32; 4]) -> Segment {
    Segment::new(s[0], s[1], s[2], s[3])
}

fn bands(s: [i32; 4]) -> Vec<Band> {
    band_pieces(&segment(s))
        .map(|b| (b.j, b.s, b.xa, b.ya, b.xb, b.yb))
        .collect()
}

/// Every contribution other than (0, 0), by row and then by column.
fn pairs(s: [i32; 4]) -> Vec<Pair> {
    band_pieces(&segment(s))
        .flat_map(|b| b.contributions().map(move |(i, c, a)| (i, b.j, c, a)))
        .collect()
}

/// V (R31) of pixels `i0..i1` of row `j` of the segments' raster.
fn row_v(segments: &[[i32; 4]], j: i32, i0: i32, i1: i32) -> Vec<i64> {
    let segments: Vec<Segment> = segments.iter().map(|&s| segment(s)).collect();
    let rows = coverage::rows(&raster_value(&segments));
    let (_, row) = rows.iter().find(|r| r.0 == j).expect("a row with entries");
    coverage::row_values(row, i0, i1)
}

fn nonzero(v: &[i64]) -> Vec<u8> {
    v.iter()
        .map(|&v| coverage::coverage(v, FillRule::NonZero))
        .collect()
}

/// One case whose contributions are all listed.
struct Case {
    number: u32,
    segment: [i32; 4],
    bands: &'static [Band],
    pairs: &'static [Pair],
}

/// Cases 1 to 20, 24 and 25.
const CASES: [Case; 22] = [
    // Vertical and horizontal.
    Case {
        number: 1,
        segment: [16, 0, 16, 32],
        bands: &[(0, 1, 16, 0, 16, 32)],
        pairs: &[(0, 0, 32, 1024)],
    },
    Case {
        number: 2,
        segment: [64, 0, 64, 32],
        bands: &[(0, 1, 64, 0, 64, 32)],
        pairs: &[(2, 0, 32, 0)],
    },
    Case {
        number: 3,
        segment: [-16, 32, -16, 0],
        bands: &[(0, -1, -16, 0, -16, 32)],
        pairs: &[(-1, 0, -32, -1024)],
    },
    Case {
        number: 4,
        segment: [5, 32, 90, 32],
        bands: &[],
        pairs: &[],
    },
    // Inside one pixel, and ends on grid lines.
    Case {
        number: 5,
        segment: [4, 3, 20, 29],
        bands: &[(0, 1, 4, 3, 20, 29)],
        pairs: &[(0, 0, 26, 624)],
    },
    Case {
        number: 6,
        segment: [16, 0, 48, 32],
        bands: &[(0, 1, 16, 0, 48, 32)],
        pairs: &[(0, 0, 32, 1792), (1, 0, 0, 256)],
    },
    Case {
        number: 7,
        segment: [48, 0, 16, 32],
        bands: &[(0, 1, 48, 0, 16, 32)],
        pairs: &[(0, 0, 32, 1792), (1, 0, 0, 256)],
    },
    Case {
        number: 8,
        segment: [48, 32, 16, 0],
        bands: &[(0, -1, 16, 0, 48, 32)],
        pairs: &[(0, 0, -32, -1792), (1, 0, 0, -256)],
    },
    Case {
        number: 9,
        segment: [24, 0, 32, 32],
        bands: &[(0, 1, 24, 0, 32, 32)],
        pairs: &[(0, 0, 32, 1792)],
    },
    Case {
        number: 10,
        segment: [32, 0, 40, 32],
        bands: &[(0, 1, 32, 0, 40, 32)],
        pairs: &[(1, 0, 32, 256)],
    },
    Case {
        number: 11,
        segment: [0, 16, 40, 64],
        bands: &[(0, 1, 0, 16, 13, 32), (1, 1, 13, 32, 40, 64)],
        pairs: &[(0, 0, 16, 208), (0, 1, 32, 1621), (1, 1, 0, 75)],
    },
    Case {
        number: 12,
        segment: [0, 0, 64, 64],
        bands: &[(0, 1, 0, 0, 32, 32), (1, 1, 32, 32, 64, 64)],
        pairs: &[(0, 0, 32, 1024), (1, 1, 32, 1024)],
    },
    // Ties in the row cut.
    Case {
        number: 13,
        segment: [0, 16, 1, 48],
        bands: &[(0, 1, 0, 16, 1, 32), (1, 1, 1, 32, 1, 48)],
        pairs: &[(0, 0, 16, 16), (0, 1, 16, 32)],
    },
    Case {
        number: 14,
        segment: [0, 16, -1, 48],
        bands: &[(0, 1, 0, 16, 0, 32), (1, 1, 0, 32, -1, 48)],
        pairs: &[(0, 0, 16, 0), (-1, 1, 16, 1008)],
    },
    // Negative coordinates.
    Case {
        number: 15,
        segment: [-50, -40, 30, 10],
        bands: &[
            (-2, 1, -50, -40, -37, -32),
            (-1, 1, -37, -32, 14, 0),
            (0, 1, 14, 0, 30, 10),
        ],
        pairs: &[
            (-2, -2, 8, 328),
            (-2, -1, 32, 2033),
            (-1, -1, 0, 1205),
            (0, -1, 0, 122),
            (0, 0, 10, 440),
        ],
    },
    Case {
        number: 16,
        segment: [-10, -5, -75, -37],
        bands: &[(-2, -1, -75, -37, -65, -32), (-1, -1, -65, -32, -10, -5)],
        pairs: &[(-3, -2, -5, -260), (-2, -1, -27, -1194), (-1, -1, 0, -237)],
    },
    // Steep.
    Case {
        number: 17,
        segment: [10, 0, 20, 96],
        bands: &[
            (0, 1, 10, 0, 13, 32),
            (1, 1, 13, 32, 17, 64),
            (2, 1, 17, 64, 20, 96),
        ],
        pairs: &[(0, 0, 32, 736), (0, 1, 32, 960), (0, 2, 32, 1184)],
    },
    // Wide and shallow.
    Case {
        number: 18,
        segment: [0, 0, 33, 1],
        bands: &[(0, 1, 0, 0, 33, 1)],
        pairs: &[(0, 0, 1, 33)],
    },
    Case {
        number: 19,
        segment: [31, 0, 33, 1],
        bands: &[(0, 1, 31, 0, 33, 1)],
        pairs: &[(1, 0, 1, 0)],
    },
    Case {
        number: 20,
        segment: [0, 0, 200, 1],
        bands: &[(0, 1, 0, 0, 200, 1)],
        pairs: &[
            (0, 0, 1, 59),
            (1, 0, 0, 49),
            (2, 0, 0, 38),
            (3, 0, 0, 29),
            (4, 0, 0, 17),
            (5, 0, 0, 8),
        ],
    },
    // The two segments of worked example 9.2 that are not horizontal.
    Case {
        number: 24,
        segment: [16, 8, 147, 58],
        bands: &[(0, 1, 16, 8, 79, 32), (1, 1, 79, 32, 147, 58)],
        pairs: &[
            (0, 0, 24, 1439),
            (1, 0, 0, 756),
            (2, 0, 0, 85),
            (2, 1, 26, 1554),
            (3, 1, 0, 856),
            (4, 1, 0, 138),
        ],
    },
    Case {
        number: 25,
        segment: [16, 58, 16, 8],
        bands: &[(0, -1, 16, 8, 16, 32), (1, -1, 16, 32, 16, 58)],
        pairs: &[(0, 0, -24, -768), (0, 1, -26, -832)],
    },
];

#[test]
fn band_pieces_pairs_and_raster_values() {
    for case in &CASES {
        let n = case.number;
        assert_eq!(bands(case.segment), case.bands, "case {n}");
        assert_eq!(pairs(case.segment), case.pairs, "case {n}");
        // No case lists a pixel twice, so its pairs are its raster value.
        let (value, count) = raster_value_and_pieces(&[segment(case.segment)]);
        let listed: Vec<Pair> = value
            .iter()
            .map(|(i, j, c, a)| (i.into(), j.into(), c, a))
            .collect();
        let mut expected = case.pairs.to_vec();
        expected.sort_by_key(|&(i, j, ..)| (j, i));
        assert_eq!(listed, expected, "case {n}");
        assert_eq!(count, case.pairs.len() as u64, "case {n}");
        // The segment taken the other way gives the same lines with the
        // other sign, and every pair negated (P4).
        let [x0, y0, x1, y1] = case.segment;
        let negated: Vec<Pair> = case
            .pairs
            .iter()
            .map(|&(i, j, c, a)| (i, j, -c, -a))
            .collect();
        assert_eq!(pairs([x1, y1, x0, y0]), negated, "case {n} reversed");
    }
}

/// "V alone" and the coverage it would give, of the cases that state them.
#[test]
fn v_alone_of_cases_1_3_and_6() {
    let v = row_v(&[[16, 0, 16, 32]], 0, -1, 3);
    assert_eq!(v, vec![0, 1024, 2048, 2048]);
    assert_eq!(nonzero(&v), vec![0, 128, 255, 255]);
    let v = row_v(&[[-16, 32, -16, 0]], 0, -2, 2);
    assert_eq!(v, vec![0, -1024, -2048, -2048]);
    let v = row_v(&[[16, 0, 48, 32]], 0, 0, 3);
    assert_eq!(v, vec![256, 1792, 2048]);
    assert_eq!(nonzero(&v), vec![32, 223, 255]);
}

/// Case 21: h = 1 and w = 5000, where q = p + 2. The case lists the first
/// and the last contributions and their number.
#[test]
fn case_21_a_band_piece_157_columns_wide() {
    let got = pairs([0, 0, 5000, 1]);
    assert_eq!(got.len(), 153);
    assert_eq!(
        got[..3],
        [(2, 0, 1, 63), (3, 0, 0, 62), (4, 0, 0, 62)],
        "nothing in columns 0 and 1"
    );
    assert_eq!(got[151..], [(153, 0, 0, 1), (154, 0, 0, 1)]);
}

/// Case 22: a full row high and 1000 subpixels wide, one contribution a
/// column.
#[test]
fn case_22_a_full_row_32_columns_wide() {
    let got = pairs([0, 0, 1000, 32]);
    let columns: Vec<i64> = got.iter().map(|p| p.0).collect();
    assert_eq!(columns, (0..32).collect::<Vec<_>>());
    assert_eq!(
        got[..3],
        [(0, 0, 32, 2016), (1, 0, 0, 1949), (2, 0, 0, 1885)]
    );
    assert_eq!(got[30..], [(30, 0, 0, 49), (31, 0, 0, 2)]);
}

/// Case 23: h = 1 across nearly the whole range of R7, where q is 1,022
/// columns right of p.
#[test]
fn case_23_a_band_piece_across_the_coordinate_range() {
    let got = pairs([-1_048_576, 0, 1_044_772, 1]);
    assert_eq!(got.len(), 64_394);
    assert_eq!(got[0], (-32_723, 0, 0, -1), "the first T that is not 0");
    let q = -31_746;
    let at = got.iter().position(|p| p.2 != 0).expect("a cover");
    assert_eq!(
        got[at - 1..=at + 1],
        [(q - 1, 0, 0, -1), (q, 0, 1, 63), (q + 1, 0, 0, 63)]
    );
    assert_eq!(at, 510, "the pixels left of q with T = 1");
    assert!(got[..at].iter().all(|p| (p.2, p.3) == (0, -1)));
}

/// Case 26: the whole fill of worked example 9.2.
#[test]
fn case_26_the_triangle_of_example_9_2() {
    let fill = [[16, 8, 147, 58], [147, 58, 16, 58], [16, 58, 16, 8]];
    let value = raster_value(&fill.map(segment));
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
    let v = row_v(&fill, 0, 0, 6);
    assert_eq!(v, vec![-671, -756, -85, 0, 0, 0]);
    assert_eq!(nonzero(&v), vec![84, 94, 11, 0, 0, 0]);
    let v = row_v(&fill, 1, 0, 6);
    assert_eq!(v, vec![-832, -1664, -1554, -856, -138, 0]);
    assert_eq!(nonzero(&v), vec![104, 207, 193, 107, 17, 0]);
}
