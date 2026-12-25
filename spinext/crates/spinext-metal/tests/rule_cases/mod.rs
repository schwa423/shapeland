// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Inputs shared by the tests of R24 to R26 on the model
//! (`model_rule_walk.rs`) and on the GPU (`gpu_rule_walk.rs`): the cases
//! worked by hand in `spinext/reports/rule-i/cases.md`, with that file's
//! contributions as literals, and segments at the limits of the condition
//! under which a kernel walks in 32 bits.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use spinext_core::layout::Segment;
use spinext_metal::model::batch::Batch;

/// A contribution (R26): column, row, cover, area.
pub type Piece = (i32, i32, i32, i32);

/// One case of `cases.md`, by its number there.
pub struct Case {
    pub number: u32,
    pub segment: Segment,
    /// How many contributions other than (0, 0) it has.
    pub count: usize,
    /// Contributions with their positions in travel order: all of them,
    /// or those `cases.md` works out where it does not list all.
    pub at: Vec<(usize, Piece)>,
}

impl Case {
    /// Requires `got`, the segment's pieces in travel order, to be the
    /// case's.
    #[track_caller]
    pub fn check(&self, what: &str, got: &[Piece]) {
        let what = format!("{what}, case {} ({:?})", self.number, self.segment);
        assert_eq!(got.len(), self.count, "{what}: pieces");
        for &(n, want) in &self.at {
            assert_eq!(got[n], want, "{what}: piece {n}");
        }
    }
}

pub fn seg(x0: i32, y0: i32, x1: i32, y1: i32) -> Segment {
    Segment { x0, y0, x1, y1 }
}

/// Cases 1 to 25. `cases.md` lists a segment's contributions by row and
/// column; here they are in travel order, which is the other way round
/// for a segment that goes left or up.
pub fn worked_cases() -> Vec<Case> {
    let whole = |number, segment, pieces: &[Piece]| Case {
        number,
        segment,
        count: pieces.len(),
        at: pieces.iter().copied().enumerate().collect(),
    };
    let part = |number, segment, count, at: &[(usize, Piece)]| Case {
        number,
        segment,
        count,
        at: at.to_vec(),
    };
    vec![
        // Vertical and horizontal.
        whole(1, seg(16, 0, 16, 32), &[(0, 0, 32, 1024)]),
        whole(2, seg(64, 0, 64, 32), &[(2, 0, 32, 0)]),
        whole(3, seg(-16, 32, -16, 0), &[(-1, 0, -32, -1024)]),
        whole(4, seg(5, 32, 90, 32), &[]),
        // Inside one pixel, and ends on grid lines.
        whole(5, seg(4, 3, 20, 29), &[(0, 0, 26, 624)]),
        whole(6, seg(16, 0, 48, 32), &[(0, 0, 32, 1792), (1, 0, 0, 256)]),
        whole(7, seg(48, 0, 16, 32), &[(1, 0, 0, 256), (0, 0, 32, 1792)]),
        whole(
            8,
            seg(48, 32, 16, 0),
            &[(1, 0, 0, -256), (0, 0, -32, -1792)],
        ),
        whole(9, seg(24, 0, 32, 32), &[(0, 0, 32, 1792)]),
        whole(10, seg(32, 0, 40, 32), &[(1, 0, 32, 256)]),
        whole(
            11,
            seg(0, 16, 40, 64),
            &[(0, 0, 16, 208), (0, 1, 32, 1621), (1, 1, 0, 75)],
        ),
        whole(12, seg(0, 0, 64, 64), &[(0, 0, 32, 1024), (1, 1, 32, 1024)]),
        // Ties in the row cut.
        whole(13, seg(0, 16, 1, 48), &[(0, 0, 16, 16), (0, 1, 16, 32)]),
        whole(14, seg(0, 16, -1, 48), &[(0, 0, 16, 0), (-1, 1, 16, 1008)]),
        // Negative coordinates.
        whole(
            15,
            seg(-50, -40, 30, 10),
            &[
                (-2, -2, 8, 328),
                (-2, -1, 32, 2033),
                (-1, -1, 0, 1205),
                (0, -1, 0, 122),
                (0, 0, 10, 440),
            ],
        ),
        whole(
            16,
            seg(-10, -5, -75, -37),
            &[(-1, -1, 0, -237), (-2, -1, -27, -1194), (-3, -2, -5, -260)],
        ),
        // Steep.
        whole(
            17,
            seg(10, 0, 20, 96),
            &[(0, 0, 32, 736), (0, 1, 32, 960), (0, 2, 32, 1184)],
        ),
        // Wide and shallow.
        whole(18, seg(0, 0, 33, 1), &[(0, 0, 1, 33)]),
        whole(19, seg(31, 0, 33, 1), &[(1, 0, 1, 0)]),
        whole(
            20,
            seg(0, 0, 200, 1),
            &[
                (0, 0, 1, 59),
                (1, 0, 0, 49),
                (2, 0, 0, 38),
                (3, 0, 0, 29),
                (4, 0, 0, 17),
                (5, 0, 0, 8),
            ],
        ),
        part(
            21,
            seg(0, 0, 5000, 1),
            153,
            &[
                (0, (2, 0, 1, 63)),
                (1, (3, 0, 0, 62)),
                (2, (4, 0, 0, 62)),
                (151, (153, 0, 0, 1)),
                (152, (154, 0, 0, 1)),
            ],
        ),
        part(
            22,
            seg(0, 0, 1000, 32),
            32,
            &[
                (0, (0, 0, 32, 2016)),
                (1, (1, 0, 0, 1949)),
                (2, (2, 0, 0, 1885)),
                (30, (30, 0, 0, 49)),
                (31, (31, 0, 0, 2)),
            ],
        ),
        // p = -32,768: 510 pairs (0, -1), the first at p + 45, come before
        // the cover at p + 1,022.
        part(
            23,
            seg(-1_048_576, 0, 1_044_772, 1),
            64_394,
            &[
                (0, (-32_723, 0, 0, -1)),
                (509, (-31_747, 0, 0, -1)),
                (510, (-31_746, 0, 1, 63)),
                (511, (-31_745, 0, 0, 63)),
            ],
        ),
        // Example 9.2's sloped and vertical segments.
        whole(
            24,
            seg(16, 8, 147, 58),
            &[
                (0, 0, 24, 1439),
                (1, 0, 0, 756),
                (2, 0, 0, 85),
                (2, 1, 26, 1554),
                (3, 1, 0, 856),
                (4, 1, 0, 138),
            ],
        ),
        whole(
            25,
            seg(16, 58, 16, 8),
            &[(0, 1, -26, -832), (0, 0, -24, -768)],
        ),
    ]
}

/// R7's largest prepared vertex coordinate.
const M: i32 = 1 << 20;

/// Segments on both sides of the two limits that keep a band piece
/// narrower than 2^13 (|dx| < 2^13, or |dx| ≤ 255·|dy|), each with
/// whether it is within them: in all four directions from points on a
/// pixel's corner, off it, and near two corners of R7's range, and each
/// also from its other end. And in all directions and from both ends too,
/// segments on both sides of the slope w = 1088·h up to which the kernels
/// count a band piece in closed form, and of the product |dx|·|dy| = 2^31;
/// and ties of that count.
pub fn limit_segments() -> Vec<(Segment, bool)> {
    let mut out = Vec::new();
    for (dx, dy, narrow) in [
        // The width, in a whole row and in one subpixel row.
        (8191, 32, true),
        (8192, 32, false),
        (8191, 1, true),
        (8192, 1, false),
        // The slope: 255·33 = 8415, 255·40 = 10,200.
        (8415, 33, true),
        (8416, 33, false),
        (10_200, 40, true),
        (10_201, 40, false),
        // The closed count, in one subpixel row and in nine.
        (1088, 1, true),
        (1089, 1, true),
        (9792, 9, false),
        (9793, 9, false),
        // The same in a whole row, and the product.
        (34_816, 32, false),
        (34_817, 32, false),
        (46_340, 46_340, true),
        (46_341, 46_341, false),
    ] {
        for (x, y) in [(0, 0), (-5, -7), (M - 10_240, M - 64), (10_240 - M, 64 - M)] {
            // The longest leave R7's range from its corners.
            if dx > 10_240 && x.abs() > 5 {
                continue;
            }
            for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let (x1, y1) = (x + sx * dx, y + sy * dy);
                out.push((seg(x, y, x1, y1), narrow));
                out.push((seg(x1, y1, x, y), narrow));
            }
        }
    }
    // One band piece each of whose ends lies δ from the column line inside
    // it, with h·δ² = w exactly. The first and the last column's quotient
    // h·δ² / w is then 1, the least that is not 0, so both pairs are counted:
    // the closed count's test at either end must be a strict one.
    for (x, w, h) in [(16, 256, 1), (14, 324, 1), (26, 108, 3)] {
        for (y0, y1) in [(0, h), (h, 0)] {
            out.push((seg(x, y0, x + w, y1), true));
            out.push((seg(x + w, y0, x, y1), true));
        }
    }
    // The same tie in the first of a segment's two band pieces, from x = 30
    // to 34 with h = 1, where δ = 2 and h·δ² = w = 4: its one cell run emits
    // 4 pairs, and 3 are counted if the last column's test, h·δ² < w, takes
    // equality too.
    out.push((seg(30, 1, 83, -12), true));
    // The least d past the kernels' NARROW_SQUARE, 11,585: column 362's far
    // line, x = 11,616, is 11,586 from the left end of a band piece with
    // h = 32, so that h·d² passes 2^32 by 565,376 and an area of the cell run
    // from cell 360 is wrong if that constant is one more.
    out.push((seg(30, 0, 12_030, 32), false));
    out
}

/// The pieces of each fill of `batch`, in the order of `pieces` (keys of
/// `batch.key`'s layout).
pub fn by_fill(batch: &Batch, pieces: &[u64]) -> Vec<Vec<Piece>> {
    let mut out = vec![Vec::new(); batch.fills.len()];
    for &key in pieces {
        let p = batch.key.unpack(key);
        let bound = batch.fills[p.fill as usize];
        out[p.fill as usize].push((
            bound.column0 + p.column as i32,
            bound.row0 + p.row as i32,
            p.cover,
            p.area,
        ));
    }
    out
}
