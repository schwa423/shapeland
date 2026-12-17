// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The anchored walk (every cut measured from the item's anchor, by a
//! division whose quotient is below 2^9) against the model's walk from
//! the segment's start: for every item of `ITEM_CELLS` cells and of 1, 2
//! and 3 cells, `anchored_item_points` equals `item_points`, and none of
//! its divisions exceeds its bound (the helper panics if one does).
//!
//! The segments: every segment from a start point in [0, 32)² stepped by
//! 3 to an end point in [−40, 73)²; seeded random segments over R7's
//! whole range (random end points, short random, near-vertical and
//! near-horizontal segments, segments through lattice points at slopes
//! 1, 2, 3 and 5 in both axes and all four directions, on the grid and
//! offset by half a pixel); and the corner-to-corner and one-off-corner
//! segments of R7's range.
//!
//! Mutation checked: `anchored_item_points()` dropping the anchor's
//! remainder (`r` taken as 0 for an item past the first cell) fails all
//! three tests. Not caught: an item's anchor moved one major line later
//! (line `first` in place of `first - 1`), since a cut measured from any
//! lattice line is exact and the quotients stay within their bound.

use std::thread;

use spinext_core::layout::{ITEM_CELLS, Segment};
use spinext_metal::model::rasterize::anchored_item_points;
use spinext_metal::model::testing::{cell_count, item_points};

/// R7's largest prepared coordinate.
const LIMIT: i64 = 1 << 20;

/// The cells per item checked.
const CELLS: [u32; 4] = [ITEM_CELLS, 1, 2, 3];

fn segment(x0: i64, y0: i64, x1: i64, y1: i64) -> Segment {
    let c = |v: i64| i32::try_from(v.clamp(-LIMIT, LIMIT)).expect("within R7");
    Segment {
        x0: c(x0),
        y0: c(y0),
        x1: c(x1),
        y1: c(y1),
    }
}

/// Checks every item of `s` at every B of `CELLS`.
#[track_caller]
fn check(s: &Segment) {
    let cells = cell_count(s);
    for b in CELLS {
        for first in (0..cells).step_by(b as usize) {
            assert_eq!(
                anchored_item_points(s, first, b),
                item_points(s, first, b),
                "{s:?}, item of {b} cells from cell {first}"
            );
        }
    }
}

/// Checks every segment of `segments`, split across the machine's cores.
fn check_all(segments: &[Segment]) {
    let threads = thread::available_parallelism().map_or(1, |n| n.get());
    let chunk = segments.len().div_ceil(threads).max(1);
    thread::scope(|scope| {
        for part in segments.chunks(chunk) {
            scope.spawn(move || part.iter().for_each(check));
        }
    });
}

#[test]
fn anchored_walk_of_every_small_segment_equals_the_walk() {
    let mut segments = Vec::new();
    for x0 in (0..32).step_by(3) {
        for y0 in (0..32).step_by(3) {
            for x1 in -40..73 {
                for y1 in -40..73 {
                    segments.push(segment(x0, y0, x1, y1));
                }
            }
        }
    }
    check_all(&segments);
}

/// SplitMix64: a fixed, seeded sequence.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [lo, hi].
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

/// 100,300 seeded segments over R7's range: 300 with random end points
/// anywhere in it, then in turn random segments of up to 6,000
/// subpixels per axis, near-vertical and near-horizontal ones (at most
/// 3 subpixels across, up to 6,000 along), and segments from a lattice
/// point (or half a pixel beside one) through lattice points at slope 1,
/// 2, 3 or 5 along either axis, in any direction.
fn random_segments() -> Vec<Segment> {
    let l = LIMIT;
    let mut rng = Rng(0x5eed_00e4);
    let mut out = Vec::new();
    for _ in 0..300 {
        out.push(segment(
            rng.range(-l, l),
            rng.range(-l, l),
            rng.range(-l, l),
            rng.range(-l, l),
        ));
    }
    for i in 0..100_000 {
        let (x0, y0) = (rng.range(-l, l), rng.range(-l, l));
        let s = match i % 4 {
            0 => segment(
                x0,
                y0,
                x0 + rng.range(-6000, 6000),
                y0 + rng.range(-6000, 6000),
            ),
            1 => segment(x0, y0, x0 + rng.range(-3, 3), y0 + rng.range(-6000, 6000)),
            2 => segment(x0, y0, x0 + rng.range(-6000, 6000), y0 + rng.range(-3, 3)),
            _ => {
                let m = [1, 2, 3, 5][rng.range(0, 3) as usize];
                let t = rng.range(-150, 150);
                let offset = [0, 16][rng.range(0, 1) as usize];
                let (x0, y0) = (
                    32 * rng.range(-30_000, 30_000),
                    32 * rng.range(-30_000, 30_000),
                );
                if rng.range(0, 1) == 0 {
                    segment(x0 + offset, y0, x0 + 32 * t, y0 + 32 * t * m)
                } else {
                    segment(x0, y0 + offset, x0 + 32 * t * m, y0 + 32 * t)
                }
            }
        };
        out.push(s);
    }
    out
}

#[test]
fn anchored_walk_of_random_segments_equals_the_walk() {
    check_all(&random_segments());
}

/// Every segment from one corner of R7's range to another, and to each
/// point one subpixel beside the other corner (inside the range).
#[test]
fn anchored_walk_of_corner_segments_equals_the_walk() {
    let l = LIMIT;
    let corners = [(-l, -l), (l, -l), (-l, l), (l, l)];
    let mut segments = Vec::new();
    for a in corners {
        for b in corners {
            if a == b {
                continue;
            }
            segments.push(segment(a.0, a.1, b.0, b.1));
            for (ox, oy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (x, y) = (b.0 + ox, b.1 + oy);
                if x.abs() <= l && y.abs() <= l {
                    segments.push(segment(a.0, a.1, x, y));
                }
            }
        }
    }
    check_all(&segments);
}
