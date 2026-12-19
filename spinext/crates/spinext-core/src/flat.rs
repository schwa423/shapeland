// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second preparation, R19b (design/016): a path flattened once per
//! level ([`flatten`]) and placed under any transform ([`place`]), with
//! the exact per-point transform ([`transform_point`],
//! [`transform_flat`]).
//!
//! [`flatten`] evaluates every f64 expression with the operations and the
//! parenthesization of the rule it cites, as `prepare` does; R19's curve
//! points come from the functions `prepare` uses. [`place`],
//! [`transform_point`] and [`transform_flat`] are not yet written.

use alloc::vec::Vec;

use crate::error::Error;
use crate::float::{ceil_i64, floor_i64, sqrt};
use crate::limits::MAX_SEGMENTS_PER_FILL;
use crate::path::{FillRule, Path, PathCommand, Point, Transform, validate_path};
use crate::prepare::{flatten_cubic_n, flatten_quad_n};
use crate::prepared::PreparedFill;

/// A path flattened at a level (R19b F1 to F6). Immutable.
///
/// The empty path has no box, origin, half-extent or exponent (F3); its
/// `bbox`, `origin` and `half_extent` are then all +0.0, `exp` is 0,
/// `q_max` is [0, 0], and `points` and `subpath_ends` are empty.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatPath {
    /// The fill rule.
    pub rule: FillRule,
    /// The level s.
    pub level: f64,
    /// x_min, x_max, y_min, y_max (F3).
    pub bbox: [f64; 4],
    /// o (F4).
    pub origin: [f64; 2],
    /// h (F4).
    pub half_extent: f64,
    /// e (F5).
    pub exp: i32,
    /// Q_x, Q_y (F6).
    pub q_max: [u32; 2],
    /// The stored points, subpaths in order.
    pub points: Vec<[i32; 2]>,
    /// One past each subpath's last point.
    pub subpath_ends: Vec<u32>,
}

/// A flattened path's integers under one placement (G5); k is 39.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// A00, A01, A10, A11.
    pub a: [i64; 4],
    /// C_x, C_y.
    pub c: [i64; 2],
}

impl FlatPath {
    /// The stored segment count (R19b F2): the sum over subpaths of k, the
    /// subpath's stored vertices, for k ≥ 2; a one-vertex subpath has
    /// none.
    pub fn segment_count(&self) -> usize {
        let mut start = 0usize;
        let mut total = 0usize;
        for &end in &self.subpath_ends {
            let k = end as usize - start;
            if k >= 2 {
                total += k;
            }
            start = end as usize;
        }
        total
    }
}

/// K2 (R19b), the f64 nearest 64/15, by its bits.
const K2: f64 = f64::from_bits(0x4011_1111_1111_1111);

/// K3 (R19b), the f64 nearest 64/5, by its bits.
const K3: f64 = f64::from_bits(0x4029_9999_9999_999A);

/// 2^20: F2's bound on a curve's r.
const R_LIMIT: f64 = 1_048_576.0;

/// 2^j as an f64, for −1022 ≤ j ≤ 1023 (R19b's 2^j).
fn pow2(j: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&j), "{j}");
    f64::from_bits(((j + 1023) as u64) << 52)
}

/// The square root of x ≥ 0 or x = +∞, with sqrt(+∞) = +∞ as IEEE 754
/// gives it. F2's m and r are infinite when a curve's control points are
/// finite but far enough apart that a sum or product overflows; such a
/// curve then fails r ≤ 2^20.
fn root(x: f64) -> f64 {
    if x.is_finite() { sqrt(x) } else { x }
}

/// The points of a command: its count, then end point and control points
/// in some order.
fn command_points(cmd: &PathCommand) -> (usize, [Point; 3]) {
    let o = Point { x: 0.0, y: 0.0 };
    match *cmd {
        PathCommand::MoveTo(p) | PathCommand::LineTo(p) => (1, [p, o, o]),
        PathCommand::QuadTo(c, p) => (2, [c, p, o]),
        PathCommand::CubicTo(c1, c2, p) => (3, [c1, c2, p]),
        PathCommand::Close => (0, [o, o, o]),
    }
}

/// R19's m for a quadratic from the current point `p0`:
/// ux = (x0 − (2·x1)) + x2, likewise uy, m = sqrt((ux·ux) + (uy·uy)).
fn quad_m(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) -> f64 {
    let ux = (p0.0 - (2.0 * p1.0)) + p2.0;
    let uy = (p0.1 - (2.0 * p1.1)) + p2.1;
    root((ux * ux) + (uy * uy))
}

/// R19's m for a cubic from the current point `p0`: the larger of the
/// lengths of u and v.
fn cubic_m(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64)) -> f64 {
    let ux = (p0.0 - (2.0 * p1.0)) + p2.0;
    let uy = (p0.1 - (2.0 * p1.1)) + p2.1;
    let vx = (p1.0 - (2.0 * p2.0)) + p3.0;
    let vy = (p1.1 - (2.0 * p2.1)) + p3.1;
    let mu = root((ux * ux) + (uy * uy));
    let mv = root((vx * vx) + (vy * vy));
    // Both are non-negative and not NaN; which one is taken when they are
    // equal does not matter.
    if mu >= mv { mu } else { mv }
}

/// R19b F2: r = sqrt((m·s)·K). Not NaN: m ≥ 0 (possibly +∞), s > 0 and
/// finite, K > 0.
fn curve_r(m: f64, s: f64, k: f64) -> f64 {
    root((m * s) * k)
}

/// R19b F2: n = max(1, ceil(r)), for r ≤ 2^20.
fn curve_n(r: f64) -> u64 {
    debug_assert!(r <= R_LIMIT, "{r}");
    ceil_i64(r).max(1) as u64
}

/// R19b: rnd(v), R20's rounding of v to the nearest integer, ties toward
/// +∞, computed as r = floor(v), f = v − r, r + 1 if f ≥ 0.5 else r.
///
/// [`Error::ExtentOutOfRange`] if v is not finite or the result does not
/// fit an `i32`. F5's range keeps every point within the box in range
/// (|q| ≤ 2^29 + 1); a curve's P_i may round outside the box by a few
/// ulps of the coordinates' magnitude, which F5 does not bound against
/// the grid.
fn rnd(v: f64) -> Result<i32, Error> {
    // |v| < 2^31 keeps `floor_i64` exact.
    if !v.is_finite() || v.abs() >= pow2(31) {
        return Err(Error::ExtentOutOfRange);
    }
    let r = floor_i64(v);
    let f = v - (r as f64);
    let q = if f >= 0.5 { r + 1 } else { r };
    i32::try_from(q).map_err(|_| Error::ExtentOutOfRange)
}

/// R19b F6: stores q = (rnd((P_x − o_x)·2^(−e)), rnd((P_y − o_y)·2^(−e)))
/// for a stored vertex P, and raises Q.
fn store(
    points: &mut Vec<[i32; 2]>,
    q_max: &mut [u32; 2],
    origin: [f64; 2],
    scale: f64,
    p: (f64, f64),
) -> Result<(), Error> {
    let qx = rnd((p.0 - origin[0]) * scale)?;
    let qy = rnd((p.1 - origin[1]) * scale)?;
    q_max[0] = q_max[0].max(qx.unsigned_abs());
    q_max[1] = q_max[1].max(qy.unsigned_abs());
    points.push([qx, qy]);
    Ok(())
}

/// Flattens a path at level `level` (R19b F1 to F6), checks in the
/// SPEC's order, the first that fails giving the error.
///
/// - F1: R9's grammar ([`Error::PathGrammar`]); then the level must be
///   finite and greater than 0 ([`Error::InvalidLevel`]); then every
///   coordinate must be finite ([`Error::NonFinitePoint`] naming the
///   first command with one).
/// - F2: each curve's r, in path order, must be at most 2^20, else
///   [`Error::TooManySegments`] with count 2^20 + 1; then the stored
///   segment count must be at most 2^20, else
///   [`Error::TooManySegments`] with that count.
/// - F3 to F5: the box, origin, half-extent and exponent; h outside
///   2^−960 ≤ h < 2^960 (and not 0) is [`Error::ExtentOutOfRange`].
/// - F6: the stored points on the grid of 2^e around the origin. A point
///   whose q does not fit an `i32` is also [`Error::ExtentOutOfRange`]
///   (see `rnd`).
///
/// The two vectors are allocated once with exact capacity: F2's counts
/// give the number of stored points and of subpaths before any point is
/// evaluated.
pub fn flatten(path: &Path, rule: FillRule, level: f64) -> Result<FlatPath, Error> {
    // F1: grammar, then the level, then the coordinates.
    validate_path(path)?;
    if !(level.is_finite() && level > 0.0) {
        return Err(Error::InvalidLevel);
    }
    for (command, cmd) in path.commands.iter().enumerate() {
        let (count, pts) = command_points(cmd);
        if !pts[..count]
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite())
        {
            return Err(Error::NonFinitePoint { command });
        }
    }

    // F2: each curve's r in path order, counting stored vertices and
    // segments; and F3's box, which cannot fail.
    let Some(first) = path.commands.first() else {
        // F3: the empty path has no box, origin, half-extent or exponent.
        return Ok(FlatPath {
            rule,
            level,
            bbox: [0.0; 4],
            origin: [0.0; 2],
            half_extent: 0.0,
            exp: 0,
            q_max: [0, 0],
            points: Vec::new(),
            subpath_ends: Vec::new(),
        });
    };
    let p0 = command_points(first).1[0];
    // x_min, x_max, y_min, y_max.
    let mut bbox = [p0.x, p0.x, p0.y, p0.y];
    // The stored vertices of the subpath being counted, and the totals of
    // the finished subpaths. Each curve adds n ≤ 2^20, so no sum nears
    // u64's range.
    let mut k: u64 = 0;
    let mut segments: u64 = 0;
    let mut stored: u64 = 0;
    let mut subpaths: usize = 0;
    let mut current = (0.0, 0.0);
    for cmd in &path.commands {
        let (count, pts) = command_points(cmd);
        for p in &pts[..count] {
            if p.x < bbox[0] {
                bbox[0] = p.x;
            }
            if p.x > bbox[1] {
                bbox[1] = p.x;
            }
            if p.y < bbox[2] {
                bbox[2] = p.y;
            }
            if p.y > bbox[3] {
                bbox[3] = p.y;
            }
        }
        match *cmd {
            PathCommand::MoveTo(p) => {
                if k >= 2 {
                    segments += k;
                }
                stored += k;
                k = 1;
                subpaths += 1;
                current = (p.x, p.y);
            }
            PathCommand::LineTo(p) => {
                k += 1;
                current = (p.x, p.y);
            }
            PathCommand::QuadTo(c, p) => {
                let r = curve_r(quad_m(current, (c.x, c.y), (p.x, p.y)), level, K2);
                if r > R_LIMIT {
                    return Err(Error::TooManySegments {
                        count: MAX_SEGMENTS_PER_FILL + 1,
                    });
                }
                k += curve_n(r);
                current = (p.x, p.y);
            }
            PathCommand::CubicTo(c1, c2, p) => {
                let m = cubic_m(current, (c1.x, c1.y), (c2.x, c2.y), (p.x, p.y));
                let r = curve_r(m, level, K3);
                if r > R_LIMIT {
                    return Err(Error::TooManySegments {
                        count: MAX_SEGMENTS_PER_FILL + 1,
                    });
                }
                k += curve_n(r);
                current = (p.x, p.y);
            }
            // R9 allows only `MoveTo` after `Close`, which finishes the
            // subpath.
            PathCommand::Close => {}
        }
    }
    if k >= 2 {
        segments += k;
    }
    stored += k;
    // F2 (R21): the stored segment count.
    if segments > MAX_SEGMENTS_PER_FILL as u64 {
        return Err(Error::TooManySegments {
            count: usize::try_from(segments).unwrap_or(usize::MAX),
        });
    }

    // F4: origin and half-extent.
    let ox = (bbox[0] * 0.5) + (bbox[1] * 0.5);
    let oy = (bbox[2] * 0.5) + (bbox[3] * 0.5);
    let mut h = bbox[1] - ox;
    for v in [ox - bbox[0], bbox[3] - oy, oy - bbox[2]] {
        if v > h {
            h = v;
        }
    }

    // F5: the exponent. h ≥ 2^−960 is normal, with biased exponent b:
    // 2^(b−1023) ≤ h < 2^(b−1022), so E = b − 1022.
    let exp = if h == 0.0 {
        0
    } else {
        if !(h >= pow2(-960) && h < pow2(960)) {
            return Err(Error::ExtentOutOfRange);
        }
        let biased = (h.to_bits() >> 52) as i32;
        (biased - 1022) - 29
    };

    // F6: the stored points, evaluated in command order. Pass 2's counts
    // fit: the segment count is at most 2^20, and each extra stored point
    // is a one-vertex subpath, one per command.
    let origin = [ox, oy];
    let scale = pow2(-exp);
    let mut points = Vec::with_capacity(stored as usize);
    let mut subpath_ends: Vec<u32> = Vec::with_capacity(subpaths);
    let mut q_max = [0u32; 2];
    for (index, cmd) in path.commands.iter().enumerate() {
        match *cmd {
            PathCommand::MoveTo(p) => {
                if index > 0 {
                    subpath_ends.push(points.len() as u32);
                }
                store(&mut points, &mut q_max, origin, scale, (p.x, p.y))?;
                current = (p.x, p.y);
            }
            PathCommand::LineTo(p) => {
                store(&mut points, &mut q_max, origin, scale, (p.x, p.y))?;
                current = (p.x, p.y);
            }
            PathCommand::QuadTo(c, p) => {
                let (c, p) = ((c.x, c.y), (p.x, p.y));
                let n = curve_n(curve_r(quad_m(current, c, p), level, K2));
                flatten_quad_n(current, c, p, n as usize, |v| {
                    store(&mut points, &mut q_max, origin, scale, v)
                })?;
                current = p;
            }
            PathCommand::CubicTo(c1, c2, p) => {
                let (c1, c2, p) = ((c1.x, c1.y), (c2.x, c2.y), (p.x, p.y));
                let n = curve_n(curve_r(cubic_m(current, c1, c2, p), level, K3));
                flatten_cubic_n(current, c1, c2, p, n as usize, |v| {
                    store(&mut points, &mut q_max, origin, scale, v)
                })?;
                current = p;
            }
            PathCommand::Close => {}
        }
    }
    subpath_ends.push(points.len() as u32);
    debug_assert_eq!(points.len() as u64, stored);
    debug_assert_eq!(subpath_ends.len(), subpaths);

    Ok(FlatPath {
        rule,
        level,
        bbox,
        origin,
        half_extent: h,
        exp,
        q_max,
        points,
        subpath_ends,
    })
}

/// Places a flattened path under (M, t) (R19b G1 to G7).
pub fn place(flat: &FlatPath, m: Transform, t: [f64; 2]) -> Result<Placed, Error> {
    let _ = (flat, m, t);
    unimplemented!("p3-2: place")
}

/// The vertex of one stored point under a placed fill (R19b's vertex
/// rule).
pub fn transform_point(p: &Placed, q: [i32; 2]) -> [i32; 2] {
    let _ = (p, q);
    unimplemented!("p3-2: transform_point")
}

/// The prepared fill of a flattened path under a placed fill.
pub fn transform_flat(flat: &FlatPath, p: &Placed) -> PreparedFill {
    let _ = (flat, p);
    unimplemented!("p3-2: transform_flat")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The empty path's field values as `FlatPath` documents them, and
    /// the stored segment count: a one-vertex subpath has none, a subpath
    /// of k ≥ 2 stored vertices has k.
    ///
    /// Mutation checked: `segment_count` counting a one-vertex subpath
    /// (`k >= 1` for `k >= 2`) fails here.
    #[test]
    fn empty_path_and_segment_count() {
        let f = flatten(&Path::new(), FillRule::EvenOdd, 3.0).expect("empty");
        assert_eq!(f.rule, FillRule::EvenOdd);
        assert_eq!(f.level.to_bits(), 3.0f64.to_bits());
        assert!(f.bbox.iter().all(|v| v.to_bits() == 0));
        assert!(f.origin.iter().all(|v| v.to_bits() == 0));
        assert_eq!(f.half_extent.to_bits(), 0);
        assert_eq!((f.exp, f.q_max), (0, [0, 0]));
        assert!(f.points.is_empty() && f.subpath_ends.is_empty());
        assert_eq!(f.segment_count(), 0);

        let mut p = Path::new();
        p.move_to(1.0, 1.0)
            .move_to(0.0, 0.0)
            .line_to(4.0, 0.0)
            .line_to(0.0, 3.0)
            .move_to(5.0, 5.0);
        let f = flatten(&p, FillRule::NonZero, 1.0).expect("flattens");
        assert_eq!(f.subpath_ends, [1, 4, 5]);
        assert_eq!(f.segment_count(), 3);
    }
}
