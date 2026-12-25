// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second preparation, R19b (design/016): a path flattened once per
//! level ([`flatten`]) and placed under any transform ([`place`]), with
//! the exact per-point transform ([`transform_point`],
//! [`transform_flat`]).
//!
//! [`flatten`] and [`place`] evaluate every f64 expression with the
//! operations and the parenthesization of the rule they cite, as
//! `prepare` does; R19's curve points come from the functions `prepare`
//! uses. Integer steps are exact: G6 in `i128`, the vertex rule in `i64`.

use alloc::vec::Vec;

use crate::error::{Error, Refusal};
use crate::float::{ceil_i64, floor_i64, sqrt};
use crate::limits::{MAX_PREPARED_COORDINATE, MAX_SEGMENTS_PER_FILL, SUBPIXELS_PER_PIXEL};
use crate::path::{FillRule, Path, PathCommand, Point, Transform, validate_path};
use crate::prepare::{flatten_cubic_n, flatten_quad_n};
use crate::prepared::{PreparedFill, Segment};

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

/// R (R19b), the f64 nearest √2 times 2^−29, by its bits.
const R: f64 = f64::from_bits(0x3E26_A09E_667F_3BCD);

/// 2^20: F2's bound on a curve's r.
const R_LIMIT: f64 = 1_048_576.0;

/// k (R19b G5): the shift of the vertex rule.
const K: i32 = 39;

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

/// Each curve's n, in path order, kept from the pass of [`flatten`] that
/// sizes the output for the pass that fills it. A path of at most
/// [`COUNTS_IN_PLACE`] curves allocates nothing here.
struct Counts {
    /// The first counts; those from `len` on are 0 and not yet given.
    first: [u32; COUNTS_IN_PLACE],
    /// The rest.
    rest: Vec<u32>,
    len: usize,
}

/// The counts [`Counts`] holds without allocating. Chosen, not measured.
const COUNTS_IN_PLACE: usize = 32;

impl Counts {
    fn new() -> Self {
        Self {
            first: [0; COUNTS_IN_PLACE],
            rest: Vec::new(),
            len: 0,
        }
    }

    /// Adds the next curve's n, at most 2^20 (F2), and returns it.
    fn push(&mut self, n: u64) -> u64 {
        debug_assert!(n <= R_LIMIT as u64, "{n}");
        match self.first.get_mut(self.len) {
            Some(slot) => *slot = n as u32,
            None => self.rest.push(n as u32),
        }
        self.len += 1;
        n
    }

    /// The n of the curve at `index` in path order.
    fn get(&self, index: usize) -> usize {
        debug_assert!(index < self.len, "{index} of {}", self.len);
        let n = match self.first.get(index) {
            Some(&n) => n,
            None => self.rest[index - COUNTS_IN_PLACE],
        };
        n as usize
    }
}

/// R19b: rnd(v), R20's rounding of v to the nearest integer, ties toward
/// +∞, computed as r = floor(v), f = v − r, r + 1 if f ≥ 0.5 else r, for
/// finite |v| < 2^62.
fn rnd(v: f64) -> i64 {
    let r = floor_i64(v);
    let f = v - (r as f64);
    if f >= 0.5 { r + 1 } else { r }
}

/// rnd(v) for a finite v of any magnitude, as an `i64`. Below 2^62 in
/// magnitude it is [`rnd`]; above, v is an integer and rnd(v) = v, which
/// `as` gives exactly below 2^63 and saturates to `i64::MIN` or
/// `i64::MAX` beyond. Every use compares the result with a bound below
/// 2^63 − 1 in magnitude, so saturation keeps each comparison's outcome.
fn rnd_wide(v: f64) -> i64 {
    debug_assert!(v.is_finite(), "{v}");
    if v.abs() < pow2(62) { rnd(v) } else { v as i64 }
}

/// R19b F6: g(v) = rnd(v) clamped to [lo, hi], for v not NaN. An infinite
/// v, and any v of magnitude at least 2^31, lies beyond both bounds on
/// its side (|lo|, |hi| ≤ 2^29), so it gives that side's bound.
fn clamped(v: f64, lo: i32, hi: i32) -> i32 {
    debug_assert!(!v.is_nan(), "{v}");
    if v >= pow2(31) {
        hi
    } else if v <= -pow2(31) {
        lo
    } else {
        // |rnd(v)| ≤ 2^31, so the clamp yields a value in [lo, hi].
        rnd(v).clamp(lo.into(), hi.into()) as i32
    }
}

/// R19b F6's grid: the origin, the scale 2^(−e), and g of the box's
/// edges, [g_x(x_min), g_x(x_max), g_y(y_min), g_y(y_max)].
struct Grid {
    origin: [f64; 2],
    scale: f64,
    edges: [i32; 4],
}

/// R19b F6: stores q for a stored vertex P, each coordinate g(P) clamped
/// to the box's grid image, and raises Q. A non-finite coordinate of P
/// is [`Error::ExtentOutOfRange`].
fn store(
    points: &mut Vec<[i32; 2]>,
    q_max: &mut [u32; 2],
    grid: &Grid,
    p: (f64, f64),
) -> Result<(), Error> {
    if !(p.0.is_finite() && p.1.is_finite()) {
        return Err(Error::ExtentOutOfRange);
    }
    // P and o are finite, so each difference and product is finite or
    // infinite, never NaN.
    let e = grid.edges;
    let qx = clamped((p.0 - grid.origin[0]) * grid.scale, e[0], e[1]);
    let qy = clamped((p.1 - grid.origin[1]) * grid.scale, e[2], e[3]);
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
/// - F6: the stored points on the grid of 2^e around the origin, each
///   coordinate clamped to the box's grid image; a stored vertex with a
///   non-finite coordinate is [`Error::ExtentOutOfRange`]. Every q then
///   lies within ±2^29, so it fits an `i32`.
///
/// The two vectors are allocated once with exact capacity: F2's counts
/// give the number of stored points and of subpaths before any point is
/// evaluated. Each curve's count is computed once, there, and kept for
/// the pass that evaluates its points.
pub fn flatten(path: &Path, rule: FillRule, level: f64) -> Result<FlatPath, Error> {
    flatten_noting_curves(path, rule, level).map(|(flat, _)| flat)
}

/// [`flatten`], and whether it met a `QuadTo` or a `CubicTo`.
fn flatten_noting_curves(
    path: &Path,
    rule: FillRule,
    level: f64,
) -> Result<(FlatPath, bool), Error> {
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
        let empty = FlatPath {
            rule,
            level,
            bbox: [0.0; 4],
            origin: [0.0; 2],
            half_extent: 0.0,
            exp: 0,
            q_max: [0, 0],
            points: Vec::new(),
            subpath_ends: Vec::new(),
        };
        return Ok((empty, false));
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
    let mut curved = false;
    let mut counts = Counts::new();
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
                curved = true;
                let r = curve_r(quad_m(current, (c.x, c.y), (p.x, p.y)), level, K2);
                if r > R_LIMIT {
                    return Err(Error::TooManySegments {
                        count: MAX_SEGMENTS_PER_FILL + 1,
                    });
                }
                k += counts.push(curve_n(r));
                current = (p.x, p.y);
            }
            PathCommand::CubicTo(c1, c2, p) => {
                curved = true;
                let m = cubic_m(current, (c1.x, c1.y), (c2.x, c2.y), (p.x, p.y));
                let r = curve_r(m, level, K3);
                if r > R_LIMIT {
                    return Err(Error::TooManySegments {
                        count: MAX_SEGMENTS_PER_FILL + 1,
                    });
                }
                k += counts.push(curve_n(r));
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
    // g of the box's edges: each (v − o)·2^(−e) has magnitude at most
    // h·2^(−e) < 2^29 (or is 0 when h = 0), so its rnd lies within ±2^29.
    let origin = [ox, oy];
    let scale = pow2(-exp);
    let edge = |v: f64, o: f64| {
        let q = rnd((v - o) * scale);
        debug_assert!(q.unsigned_abs() <= 1 << 29, "{q}");
        q as i32
    };
    let grid = Grid {
        origin,
        scale,
        edges: [
            edge(bbox[0], ox),
            edge(bbox[1], ox),
            edge(bbox[2], oy),
            edge(bbox[3], oy),
        ],
    };
    let mut points = Vec::with_capacity(stored as usize);
    let mut subpath_ends: Vec<u32> = Vec::with_capacity(subpaths);
    let mut q_max = [0u32; 2];
    // The index in `counts` of the next curve's count.
    let mut curve = 0;
    for (index, cmd) in path.commands.iter().enumerate() {
        match *cmd {
            PathCommand::MoveTo(p) => {
                if index > 0 {
                    subpath_ends.push(points.len() as u32);
                }
                store(&mut points, &mut q_max, &grid, (p.x, p.y))?;
                current = (p.x, p.y);
            }
            PathCommand::LineTo(p) => {
                store(&mut points, &mut q_max, &grid, (p.x, p.y))?;
                current = (p.x, p.y);
            }
            PathCommand::QuadTo(c, p) => {
                let (c, p) = ((c.x, c.y), (p.x, p.y));
                let n = counts.get(curve);
                curve += 1;
                flatten_quad_n(current, c, p, n, |v| {
                    store(&mut points, &mut q_max, &grid, v)
                })?;
                current = p;
            }
            PathCommand::CubicTo(c1, c2, p) => {
                let (c1, c2, p) = ((c1.x, c1.y), (c2.x, c2.y), (p.x, p.y));
                let n = counts.get(curve);
                curve += 1;
                flatten_cubic_n(current, c1, c2, p, n, |v| {
                    store(&mut points, &mut q_max, &grid, v)
                })?;
                current = p;
            }
            PathCommand::Close => {}
        }
    }
    subpath_ends.push(points.len() as u32);
    debug_assert_eq!(points.len() as u64, stored);
    debug_assert_eq!(subpath_ends.len(), subpaths);
    debug_assert_eq!(curve, counts.len);

    let flat = FlatPath {
        rule,
        level,
        bbox,
        origin,
        half_extent: h,
        exp,
        q_max,
        points,
        subpath_ends,
    };
    Ok((flat, curved))
}

/// Places a flattened path under (M, t) (R19b G1 to G7), checks in the
/// SPEC's order, the first that fails giving the error or refusal.
///
/// - G1: an entry of M or t not finite is [`Error::NonFiniteTransform`].
///   The empty path is checked by G1 only; its `Placed` is all zeros and
///   gives no segments.
/// - G2 to G7: [`Error::Refused`] with [`Refusal::Level`],
///   [`Refusal::Range`], [`Refusal::Origin`], [`Refusal::Matrix`],
///   [`Refusal::Rows`] or [`Refusal::Budget`]. A non-finite ‖M‖_F fails
///   G2; a non-finite f64 given to rnd in G5 fails G5.
///
/// Each f64 expression is evaluated with the SPEC's operations and
/// grouping; G6 is exact in `i128`.
pub fn place(flat: &FlatPath, m: Transform, t: [f64; 2]) -> Result<Placed, Error> {
    // G1.
    if ![m.m00, m.m01, m.m10, m.m11, t[0], t[1]]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err(Error::NonFiniteTransform);
    }
    if flat.points.is_empty() {
        return Ok(Placed {
            a: [0; 4],
            c: [0; 2],
        });
    }
    let refuse = |r| Err(Error::Refused(r));

    // G2: ‖M‖_F ≤ s. The squares are not NaN, so neither is the norm; an
    // infinite sum gives an infinite norm, which fails.
    let norm = root(((m.m00 * m.m00) + (m.m01 * m.m01)) + ((m.m10 * m.m10) + (m.m11 * m.m11)));
    if norm > flat.level {
        return refuse(Refusal::Level);
    }

    // G3: every corner of the box under (M, t) finite, |32·x'| and
    // |32·y'| at most 2^20 − 2.
    let [x_min, x_max, y_min, y_max] = flat.bbox;
    let limit = 1_048_574.0;
    for (x, y) in [
        (x_min, y_min),
        (x_max, y_min),
        (x_min, y_max),
        (x_max, y_max),
    ] {
        let xp = ((m.m00 * x) + (m.m01 * y)) + t[0];
        let yp = ((m.m10 * x) + (m.m11 * y)) + t[1];
        // A NaN or infinite x' fails the comparison.
        if !((32.0 * xp).abs() <= limit && (32.0 * yp).abs() <= limit) {
            return refuse(Refusal::Range);
        }
    }

    // G4: Σ_0, Σ_1 ≤ 2^36.
    let [ox, oy] = flat.origin;
    let sigma0 = ((m.m00 * ox).abs() + (m.m01 * oy).abs()) + t[0].abs();
    let sigma1 = ((m.m10 * ox).abs() + (m.m11 * oy).abs()) + t[1].abs();
    if !(sigma0 <= pow2(36) && sigma1 <= pow2(36)) {
        return refuse(Refusal::Origin);
    }
    let sigma = if sigma0 >= sigma1 { sigma0 } else { sigma1 };

    // G5: A_ij = rnd(m_ij·2^(e+5+k)) with |A_ij| < 2^62, and C. For
    // finite |v| < 2^62, |rnd(v)| < 2^62 (v ≥ 2^53 is an integer); for
    // |v| ≥ 2^62, |rnd(v)| ≥ 2^62. So the bound is checked on v.
    let a_scale = pow2(flat.exp + 5 + K);
    let mut a = [0i64; 4];
    for (a, mij) in a.iter_mut().zip([m.m00, m.m01, m.m10, m.m11]) {
        let v = mij * a_scale;
        // v is not NaN (m_ij and the scale are finite).
        if v.abs() >= pow2(62) {
            return refuse(Refusal::Matrix);
        }
        *a = rnd(v);
    }
    let x_o = ((m.m00 * ox) + (m.m01 * oy)) + t[0];
    let y_o = ((m.m10 * ox) + (m.m11 * oy)) + t[1];
    let c_scale = pow2(5 + K);
    let (vx, vy) = (x_o * c_scale, y_o * c_scale);
    if !(vx.is_finite() && vy.is_finite()) {
        return refuse(Refusal::Matrix);
    }
    let c = [rnd_wide(vx), rnd_wide(vy)];

    // G6: each row's |A_i0|·Q_x + |A_i1|·Q_y + |C_i| + 2^(k−1) < 2^63,
    // exactly. A saturated C (see `rnd_wide`) fails here as the exact
    // value does.
    let [qx, qy] = flat.q_max.map(i128::from);
    for i in 0..2 {
        let row = i128::from(a[2 * i]).abs() * qx
            + i128::from(a[2 * i + 1]).abs() * qy
            + i128::from(c[i]).abs()
            + (1i128 << (K - 1));
        if row >= 1i128 << 63 {
            return refuse(Refusal::Rows);
        }
    }

    // G7: ε ≤ 2^−8.
    let eps =
        ((((norm * flat.half_extent) * R) + pow2(25 - K)) + pow2(-(K + 6))) + (pow2(-50) * sigma);
    // Every term is non-negative and not NaN, so ε is not NaN.
    if eps > pow2(-8) {
        return refuse(Refusal::Budget);
    }

    Ok(Placed { a, c })
}

/// The vertex of one stored point under a placed fill (R19b's vertex
/// rule): X = ⌊(S_x + 2^(k−1)) / 2^k⌋ with S_x = (A00·q_x + A01·q_y) +
/// C_x, likewise Y with row 1.
///
/// For a `Placed` from [`place`] and a point of the same `FlatPath`, G6
/// keeps every product and sum below 2^63 in magnitude, and G3 with G7
/// keeps |X|, |Y| ≤ 2^20 − 1, so the result fits an `i32`.
pub fn transform_point(p: &Placed, q: [i32; 2]) -> [i32; 2] {
    let [qx, qy] = q.map(i64::from);
    let row = |a0: i64, a1: i64, c: i64| {
        let s = (a0 * qx + a1 * qy) + c;
        // An arithmetic shift right is floor division by 2^k.
        let v = (s + (1i64 << (K - 1))) >> K;
        debug_assert!(i32::try_from(v).is_ok(), "{v}");
        v as i32
    };
    [row(p.a[0], p.a[1], p.c[0]), row(p.a[2], p.a[3], p.c[1])]
}

/// The prepared fill of a flattened path under a placed fill (R19b): for
/// each subpath in path order with vertices v_0, ..., v_{k−1}, k ≥ 2, the
/// segments v_0 → v_1, ..., v_{k−2} → v_{k−1}, then v_{k−1} → v_0,
/// zero-length segments kept; a one-vertex subpath gives none.
///
/// The segments are written with exact capacity, the stored segment
/// count. `p` must come from [`place`] for `flat`, which has checked
/// everything, so this cannot fail.
pub fn transform_flat(flat: &FlatPath, p: &Placed) -> PreparedFill {
    let mut segments = Vec::with_capacity(flat.segment_count());
    let mut start = 0usize;
    for &end in &flat.subpath_ends {
        let end = end as usize;
        let sub = &flat.points[start..end];
        start = end;
        if sub.len() < 2 {
            continue;
        }
        let first = transform_point(p, sub[0]);
        let mut prev = first;
        for &q in &sub[1..] {
            let v = transform_point(p, q);
            segments.push(Segment::new(prev[0], prev[1], v[0], v[1]));
            prev = v;
        }
        segments.push(Segment::new(prev[0], prev[1], first[0], first[1]));
    }
    debug_assert_eq!(segments.len(), flat.segment_count());
    PreparedFill {
        segments,
        rule: flat.rule,
    }
}

/// design/017's figures of a flattened path ("The API"): its fields but
/// its points, and what the upload checks compute from the points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatFigures {
    /// The `FlatPath`'s, unchanged.
    pub rule: FillRule,
    /// s.
    pub level: f64,
    /// F3's box, path units.
    pub bbox: [f64; 4],
    /// o.
    pub origin: [f64; 2],
    /// h.
    pub half_extent: f64,
    /// e.
    pub exp: i32,
    /// Q.
    pub q_max: [u32; 2],
    /// `points.is_empty()`.
    pub empty: bool,
    /// n, closing segments included.
    pub segments: u32,
    /// Subpaths of at least 2 stored points.
    pub subpaths: u32,
    /// q_x min, q_x max, q_y min, q_y max over the kept subpaths; all 0
    /// when n = 0.
    pub stored_box: [i32; 4],
    /// L_x, stored units.
    pub lx: u64,
    /// L_y.
    pub ly: u64,
}

/// design/017's bounds of a flat fill under a [`Placed`]; all 0 when
/// n = 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlacedBounds {
    /// The corner box in pixels: Y min `div_euclid` 32.
    pub row0: i32,
    /// X min `div_euclid` 32.
    pub column0: i32,
    /// Y max `div_euclid` 32, less `row0`, plus 1.
    pub rows: u32,
    /// Likewise X.
    pub columns: u32,
    /// P.
    pub pieces: u64,
    /// I.
    pub items: u64,
}

/// The largest |q| `flatten` stores (R19b F6): 2^29.
const Q_LIMIT: u32 = 1 << 29;

/// F5's range of e: −988 ≤ e ≤ 931.
const EXP_RANGE: core::ops::RangeInclusive<i32> = -988..=931;

/// design/017 "What lives on the GPU": the upload checks, and the
/// figures computed in the same pass; a failure is
/// [`Error::InvalidFlatPath`].
///
/// The checks: `subpath_ends` non-decreasing, each at most the point
/// count, the last equal to it (or both empty); every |q| at most 2^29
/// and at most Q on its axis; the level finite and positive; e within
/// F5's range, −988 ≤ e ≤ 931, and e = 0 when h = 0; n at most 2^20
/// (R21). The figures: the path's fields but its points; `empty`; n and
/// the subpaths of at least two stored points; the box of those
/// subpaths' points (all 0 when n = 0); and L_x = Σ|Δq_x|, L_y = Σ|Δq_y|
/// over the stored segments, closing ones included.
pub fn validate_flat(f: &FlatPath) -> Result<FlatFigures, Error> {
    let invalid = Err(Error::InvalidFlatPath);
    if !(f.level.is_finite() && f.level > 0.0) {
        return invalid;
    }
    if !EXP_RANGE.contains(&f.exp) || (f.half_extent == 0.0 && f.exp != 0) {
        return invalid;
    }
    let len = f.points.len();
    match f.subpath_ends.last() {
        None if len != 0 => return invalid,
        Some(&last) if last as usize != len => return invalid,
        _ => {}
    }
    let q_limit = [Q_LIMIT.min(f.q_max[0]), Q_LIMIT.min(f.q_max[1])];
    // n ≤ 2^20 is checked as each subpath is counted, so no sum nears
    // u64's range: each |Δq| is at most 2^30.
    let mut segments: u64 = 0;
    let mut subpaths: u32 = 0;
    let mut stored_box = [i32::MAX, i32::MIN, i32::MAX, i32::MIN];
    let (mut lx, mut ly) = (0u64, 0u64);
    let mut start = 0usize;
    for &end in &f.subpath_ends {
        let end = end as usize;
        if end < start || end > len {
            return invalid;
        }
        let sub = &f.points[start..end];
        start = end;
        for q in sub {
            if q[0].unsigned_abs() > q_limit[0] || q[1].unsigned_abs() > q_limit[1] {
                return invalid;
            }
        }
        if sub.len() < 2 {
            continue;
        }
        segments += sub.len() as u64;
        if segments > MAX_SEGMENTS_PER_FILL as u64 {
            return invalid;
        }
        subpaths += 1;
        // Each stored point starts one segment; the last one's successor
        // is the subpath's first point.
        for (i, q) in sub.iter().enumerate() {
            let next = sub[(i + 1) % sub.len()];
            stored_box[0] = stored_box[0].min(q[0]);
            stored_box[1] = stored_box[1].max(q[0]);
            stored_box[2] = stored_box[2].min(q[1]);
            stored_box[3] = stored_box[3].max(q[1]);
            lx += (i64::from(next[0]) - i64::from(q[0])).unsigned_abs();
            ly += (i64::from(next[1]) - i64::from(q[1])).unsigned_abs();
        }
    }
    if segments == 0 {
        stored_box = [0; 4];
    }
    Ok(FlatFigures {
        rule: f.rule,
        level: f.level,
        bbox: f.bbox,
        origin: f.origin,
        half_extent: f.half_extent,
        exp: f.exp,
        q_max: f.q_max,
        empty: f.points.is_empty(),
        segments: segments as u32,
        subpaths,
        stored_box,
        lx,
        ly,
    })
}

/// design/017 "The API": [`place`]'s checks and arithmetic (R19b G1 to
/// G7) on a path's figures, outcome for outcome. The early return for
/// the empty path reads `empty` (no stored point at all), not n = 0: a
/// path of one `MoveTo` still runs G2 to G7.
pub fn place_figures(f: &FlatFigures, m: Transform, t: [f64; 2]) -> Result<Placed, Error> {
    // G1.
    if ![m.m00, m.m01, m.m10, m.m11, t[0], t[1]]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err(Error::NonFiniteTransform);
    }
    if f.empty {
        return Ok(Placed {
            a: [0; 4],
            c: [0; 2],
        });
    }
    let refuse = |r| Err(Error::Refused(r));

    // G2: ‖M‖_F ≤ s. The squares are not NaN, so neither is the norm; an
    // infinite sum gives an infinite norm, which fails.
    let norm = root(((m.m00 * m.m00) + (m.m01 * m.m01)) + ((m.m10 * m.m10) + (m.m11 * m.m11)));
    if norm > f.level {
        return refuse(Refusal::Level);
    }

    // G3: every corner of the box under (M, t) finite, |32·x'| and
    // |32·y'| at most 2^20 − 2.
    let [x_min, x_max, y_min, y_max] = f.bbox;
    let limit = 1_048_574.0;
    for (x, y) in [
        (x_min, y_min),
        (x_max, y_min),
        (x_min, y_max),
        (x_max, y_max),
    ] {
        let xp = ((m.m00 * x) + (m.m01 * y)) + t[0];
        let yp = ((m.m10 * x) + (m.m11 * y)) + t[1];
        // A NaN or infinite x' fails the comparison.
        if !((32.0 * xp).abs() <= limit && (32.0 * yp).abs() <= limit) {
            return refuse(Refusal::Range);
        }
    }

    // G4: Σ_0, Σ_1 ≤ 2^36.
    let [ox, oy] = f.origin;
    let sigma0 = ((m.m00 * ox).abs() + (m.m01 * oy).abs()) + t[0].abs();
    let sigma1 = ((m.m10 * ox).abs() + (m.m11 * oy).abs()) + t[1].abs();
    if !(sigma0 <= pow2(36) && sigma1 <= pow2(36)) {
        return refuse(Refusal::Origin);
    }
    let sigma = if sigma0 >= sigma1 { sigma0 } else { sigma1 };

    // G5: A_ij = rnd(m_ij·2^(e+5+k)) with |A_ij| < 2^62, and C. For
    // finite |v| < 2^62, |rnd(v)| < 2^62 (v ≥ 2^53 is an integer); for
    // |v| ≥ 2^62, |rnd(v)| ≥ 2^62. So the bound is checked on v.
    let a_scale = pow2(f.exp + 5 + K);
    let mut a = [0i64; 4];
    for (a, mij) in a.iter_mut().zip([m.m00, m.m01, m.m10, m.m11]) {
        let v = mij * a_scale;
        // v is not NaN (m_ij and the scale are finite).
        if v.abs() >= pow2(62) {
            return refuse(Refusal::Matrix);
        }
        *a = rnd(v);
    }
    let x_o = ((m.m00 * ox) + (m.m01 * oy)) + t[0];
    let y_o = ((m.m10 * ox) + (m.m11 * oy)) + t[1];
    let c_scale = pow2(5 + K);
    let (vx, vy) = (x_o * c_scale, y_o * c_scale);
    if !(vx.is_finite() && vy.is_finite()) {
        return refuse(Refusal::Matrix);
    }
    let c = [rnd_wide(vx), rnd_wide(vy)];

    // G6: each row's |A_i0|·Q_x + |A_i1|·Q_y + |C_i| + 2^(k−1) < 2^63,
    // exactly. A saturated C (see `rnd_wide`) fails here as the exact
    // value does.
    if !rows_fit(f.q_max, &a, &c) {
        return refuse(Refusal::Rows);
    }

    // G7: ε ≤ 2^−8.
    let eps =
        ((((norm * f.half_extent) * R) + pow2(25 - K)) + pow2(-(K + 6))) + (pow2(-50) * sigma);
    // Every term is non-negative and not NaN, so ε is not NaN.
    if eps > pow2(-8) {
        return refuse(Refusal::Budget);
    }

    Ok(Placed { a, c })
}

/// R19b G6, exactly in `i128`: each row's |A_i0|·Q_x + |A_i1|·Q_y +
/// |C_i| + 2^(k−1) is less than 2^63.
fn rows_fit(q_max: [u32; 2], a: &[i64; 4], c: &[i64; 2]) -> bool {
    let [qx, qy] = q_max.map(i128::from);
    (0..2).all(|i| {
        let row = i128::from(a[2 * i]).abs() * qx
            + i128::from(a[2 * i + 1]).abs() * qy
            + i128::from(c[i]).abs()
            + (1i128 << (K - 1));
        row < 1i128 << 63
    })
}

/// The vertex rule on one point in `i128`: ⌊(S + 2^(k−1)) / 2^k⌋ with S =
/// (A_i0·q_x + A_i1·q_y) + C_i, for both rows. Equal to
/// [`transform_point`] wherever that is exact, and defined for any
/// figures.
fn vertex_wide(p: &Placed, q: [i32; 2]) -> [i128; 2] {
    let [qx, qy] = q.map(i128::from);
    let row = |a0: i64, a1: i64, c: i64| {
        let s = (i128::from(a0) * qx + i128::from(a1) * qy) + i128::from(c);
        // An arithmetic shift right is floor division by 2^k.
        (s + (1i128 << (K - 1))) >> K
    };
    [row(p.a[0], p.a[1], p.c[0]), row(p.a[2], p.a[3], p.c[1])]
}

/// design/017 "The per-frame work", item 1: for n = 0, nothing to check
/// and every field 0. Otherwise G6's row check exactly in `i128` (as
/// [`place`]), and the corner box's four vertices (the corners of the
/// stored points' box under the vertex rule), each |X|, |Y| at most 2^20;
/// a failure is [`Error::PlacedOutOfRange`]. Then the corner box in
/// pixels by `div_euclid(32)`, P ([`piece_bound`]) and I ([`item_bound`]).
pub fn validate_placed(f: &FlatFigures, p: &Placed) -> Result<PlacedBounds, Error> {
    if f.segments == 0 {
        return Ok(PlacedBounds::default());
    }
    if !rows_fit(f.q_max, &p.a, &p.c) {
        return Err(Error::PlacedOutOfRange);
    }
    let [x_min, x_max, y_min, y_max] = f.stored_box;
    let limit = i128::from(MAX_PREPARED_COORDINATE);
    // X min, X max, Y min, Y max over the four vertices.
    let mut corner = [i128::MAX, i128::MIN, i128::MAX, i128::MIN];
    for q in [
        [x_min, y_min],
        [x_max, y_min],
        [x_min, y_max],
        [x_max, y_max],
    ] {
        let [x, y] = vertex_wide(p, q);
        if x.abs() > limit || y.abs() > limit {
            return Err(Error::PlacedOutOfRange);
        }
        corner[0] = corner[0].min(x);
        corner[1] = corner[1].max(x);
        corner[2] = corner[2].min(y);
        corner[3] = corner[3].max(y);
    }
    // Every coordinate is within ±2^20, so each fits an i32.
    let [x0, x1, y0, y1] = corner.map(|v| v as i32);
    let s = SUBPIXELS_PER_PIXEL;
    let (row0, column0) = (y0.div_euclid(s), x0.div_euclid(s));
    Ok(PlacedBounds {
        row0,
        column0,
        rows: (y1.div_euclid(s) - row0 + 1) as u32,
        columns: (x1.div_euclid(s) - column0 + 1) as u32,
        pieces: piece_bound(f, p.a),
        items: item_bound(f, p.a),
    })
}

/// design/017 "Sizes without a readback": the numerator
/// (|A00| + |A10|)·L_x + (|A01| + |A11|)·L_y in `u128`, and n. Under G6
/// on figures from [`validate_flat`] it is below 2^86; past that it
/// saturates.
fn bound_terms(f: &FlatFigures, a: [i64; 4]) -> (u128, u128) {
    let [a00, a01, a10, a11] = a.map(|v| u128::from(v.unsigned_abs()));
    let x = (a00 + a10).saturating_mul(u128::from(f.lx));
    let y = (a01 + a11).saturating_mul(u128::from(f.ly));
    (x.saturating_add(y), u128::from(f.segments))
}

/// A bound computed in `u128` as a `u64`. Under G6 every bound fits (P <
/// 2^42); a value past `u64::MAX`, from a placement past G6, saturates.
fn to_u64(v: u128) -> u64 {
    u64::try_from(v).unwrap_or(u64::MAX)
}

/// design/017 "Sizes without a readback": the piece bound P =
/// ⌈((|A00| + |A10|)·L_x + (|A01| + |A11|)·L_y) / 2^44⌉ + ⌈n/16⌉ + 3n,
/// in `u128`; 0 if n = 0.
pub fn piece_bound(f: &FlatFigures, a: [i64; 4]) -> u64 {
    if f.segments == 0 {
        return 0;
    }
    let (num, n) = bound_terms(f, a);
    to_u64(num.div_ceil(1 << 44) + n.div_ceil(16) + 3 * n)
}

/// design/017 "Sizes without a readback": the item bound I = ⌈(the
/// numerator of P) / 2^47⌉ + ⌈n/128⌉ + ⌈9n/8⌉, in `u128`; 0 if n = 0.
pub fn item_bound(f: &FlatFigures, a: [i64; 4]) -> u64 {
    if f.segments == 0 {
        return 0;
    }
    let (num, n) = bound_terms(f, a);
    to_u64(num.div_ceil(1 << 47) + n.div_ceil(128) + (9 * n).div_ceil(8))
}

/// design/018 section 3: a flattened path and its figures, which only
/// [`CheckedFlat::flatten`] and [`CheckedFlat::new`] construct (by
/// [`validate_flat`]), so that a renderer taking one need not validate the
/// path again.
///
/// design/032 section 1: it is marked ([`CheckedFlat::every_level`]) when
/// [`CheckedFlat::flatten`] met no curve command. Two witnesses that
/// differ in the mark alone are not equal.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedFlat {
    path: FlatPath,
    figures: FlatFigures,
    every_level: bool,
}

impl CheckedFlat {
    /// [`flatten`], then [`CheckedFlat::new`] of the flat, marked if `path`
    /// has no `QuadTo` and no `CubicTo`; or the first error of the two.
    pub fn flatten(path: &Path, rule: FillRule, level: f64) -> Result<Self, Error> {
        let (flat, curved) = flatten_noting_curves(path, rule, level)?;
        Ok(Self {
            every_level: !curved,
            ..Self::new(flat)?
        })
    }

    /// [`validate_flat`] of `path`: the witness of the path and its
    /// figures, or that function's error. It is never marked, as a flat
    /// does not say whether its path had a curve:
    /// [`CheckedFlat::flatten`] gives a witness that can be held once for
    /// every level.
    pub fn new(path: FlatPath) -> Result<Self, Error> {
        let figures = validate_flat(&path)?;
        Ok(Self {
            path,
            figures,
            every_level: false,
        })
    }

    /// Whether the witness is marked: its path is known to have no curve
    /// command, so that its flat at any other level (finite, above 0)
    /// differs in `level` alone (design/027 section 1).
    pub fn every_level(&self) -> bool {
        self.every_level
    }

    /// The path.
    pub fn path(&self) -> &FlatPath {
        &self.path
    }

    /// Its figures, as [`validate_flat`] gave them.
    pub fn figures(&self) -> &FlatFigures {
        &self.figures
    }
}

/// design/018 section 3: a [`Placed`], its [`PlacedBounds`] and the
/// figure fields [`validate_placed`] read, which only
/// [`CheckedPlaced::new`] constructs (by [`validate_placed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedPlaced {
    placed: Placed,
    bounds: PlacedBounds,
    key: FigureKey,
}

impl CheckedPlaced {
    /// [`validate_placed`] of `p` on `f`: the witness of the placement,
    /// its bounds and `f`'s fields that function reads, or its error.
    pub fn new(f: &FlatFigures, p: Placed) -> Result<Self, Error> {
        let bounds = validate_placed(f, &p)?;
        Ok(Self {
            placed: p,
            bounds,
            key: FigureKey::of(f),
        })
    }

    /// The placement.
    pub fn placed(&self) -> Placed {
        self.placed
    }

    /// Its bounds, as [`validate_placed`] gave them.
    pub fn bounds(&self) -> PlacedBounds {
        self.bounds
    }

    /// Whether `f` has the fields `validate_placed` read.
    pub fn fits(&self, f: &FlatFigures) -> bool {
        self.key == FigureKey::of(f)
    }
}

/// The fields of [`FlatFigures`] that [`validate_placed`] reads:
/// `segments`, `q_max`, `stored_box`, `lx`, `ly`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FigureKey {
    segments: u32,
    q_max: [u32; 2],
    stored_box: [i32; 4],
    lx: u64,
    ly: u64,
}

impl FigureKey {
    /// `f`'s fields that [`validate_placed`] reads.
    fn of(f: &FlatFigures) -> Self {
        Self {
            segments: f.segments,
            q_max: f.q_max,
            stored_box: f.stored_box,
            lx: f.lx,
            ly: f.ly,
        }
    }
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

    /// The vertex rule's floor and tie: S = 2^38 gives 1, S = 2^38 − 1
    /// gives 0, S = −2^38 gives 0, S = −2^38 − 1 gives −1.
    ///
    /// Mutations checked: truncating division (`/ (1 << K)` for `>> K`)
    /// fails the last case; dropping the tie term 2^(k−1) fails the first.
    #[test]
    fn vertex_rule_floor_and_tie() {
        let t = 1i64 << 38;
        let p = |cx: i64| Placed {
            a: [1, 0, 0, 1],
            c: [cx, 0],
        };
        assert_eq!(transform_point(&p(t), [0, 0]), [1, 0]);
        assert_eq!(transform_point(&p(t), [-1, 0]), [0, 0]);
        assert_eq!(transform_point(&p(-t), [0, 0]), [0, 0]);
        assert_eq!(transform_point(&p(-t), [-1, 0]), [-1, 0]);
        assert_eq!(transform_point(&p(0), [0, -1]), [0, 0]);
    }

    /// F6's g beyond the box: an infinite or very large product gives the
    /// edge on its side; a product within range is rounded and clamped.
    ///
    /// Mutation checked: removing the `v >= 2^31` branch of `clamped`
    /// fails here (rnd of +∞).
    #[test]
    fn clamp_beyond_the_box() {
        assert_eq!(clamped(f64::INFINITY, -5, 7), 7);
        assert_eq!(clamped(f64::NEG_INFINITY, -5, 7), -5);
        assert_eq!(clamped(1e300, -5, 7), 7);
        assert_eq!(clamped(-1e300, -5, 7), -5);
        assert_eq!(clamped(6.5, -5, 7), 7);
        assert_eq!(clamped(7.5, -5, 7), 7);
        assert_eq!(clamped(-5.5, -5, 7), -5);
        assert_eq!(clamped(-5.6, -5, 7), -5);
        assert_eq!(clamped(2.25, -5, 7), 2);
    }

    /// Stored points, subpath ends and Q.
    type Stored = (Vec<[i32; 2]>, Vec<u32>, [u32; 2]);

    /// The stored points, subpath ends and Q of `path` at `flat`'s level
    /// and grid, each curve's n computed from its control points where
    /// its points are evaluated.
    fn stored_with_own_counts(path: &Path, flat: &FlatPath) -> Result<Stored, Error> {
        let scale = pow2(-flat.exp);
        let edge = |v: f64, axis: usize| rnd((v - flat.origin[axis]) * scale) as i32;
        let grid = Grid {
            origin: flat.origin,
            scale,
            edges: [
                edge(flat.bbox[0], 0),
                edge(flat.bbox[1], 0),
                edge(flat.bbox[2], 1),
                edge(flat.bbox[3], 1),
            ],
        };
        let (mut points, mut ends, mut q_max) = (Vec::new(), Vec::new(), [0u32; 2]);
        let mut current = (0.0, 0.0);
        for (index, cmd) in path.commands.iter().enumerate() {
            let mut put = |v| store(&mut points, &mut q_max, &grid, v);
            match *cmd {
                PathCommand::MoveTo(p) => {
                    current = (p.x, p.y);
                    put(current)?;
                    if index > 0 {
                        ends.push(points.len() as u32 - 1);
                    }
                }
                PathCommand::LineTo(p) => {
                    current = (p.x, p.y);
                    put(current)?;
                }
                PathCommand::QuadTo(c, p) => {
                    let (c, p) = ((c.x, c.y), (p.x, p.y));
                    let n = curve_n(curve_r(quad_m(current, c, p), flat.level, K2));
                    flatten_quad_n(current, c, p, n as usize, put)?;
                    current = p;
                }
                PathCommand::CubicTo(c1, c2, p) => {
                    let (c1, c2, p) = ((c1.x, c1.y), (c2.x, c2.y), (p.x, p.y));
                    let n = curve_n(curve_r(cubic_m(current, c1, c2, p), flat.level, K3));
                    flatten_cubic_n(current, c1, c2, p, n as usize, put)?;
                    current = p;
                }
                PathCommand::Close => {}
            }
        }
        ends.push(points.len() as u32);
        Ok((points, ends, q_max))
    }

    /// The counts kept between `flatten`'s passes are each curve's own:
    /// on seeded paths of 0 to 80 curves, quadratic and cubic, of sizes
    /// that give n from 1 to hundreds, among lines and closed and open
    /// subpaths, the output equals that of counts computed anew for each
    /// curve. Some paths have more curves than `Counts` holds in place,
    /// some exactly as many.
    #[test]
    fn kept_counts_are_each_curves_own() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut below = |n: u64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let (mut longer, mut exact, mut many) = (0, 0, 0);
        for case in 0..400 {
            let curves = if case % 4 == 0 {
                COUNTS_IN_PLACE
            } else {
                below(81) as usize
            };
            // Each point's distance from the origin varies by up to 2^14,
            // so that neighbouring curves' counts differ.
            let mut point = || {
                let size = (1u64 << below(15)) as f64;
                let mut axis = || (below(2001) as f64 / 1000.0 - 1.0) * size;
                let x = axis();
                Point::new(x, axis())
            };
            let mut p = Path::new();
            let start = point();
            p.move_to(start.x, start.y);
            for i in 0..curves {
                match (case + i * i) % 5 {
                    0 => {
                        let q = point();
                        p.line_to(q.x, q.y);
                    }
                    1 => {
                        let q = point();
                        if i % 2 == 0 {
                            p.close();
                        }
                        p.move_to(q.x, q.y);
                    }
                    _ => {}
                }
                if (case + i) % 3 == 0 {
                    p.quad_to(point(), point());
                } else {
                    p.cubic_to(point(), point(), point());
                }
            }
            let level = [0.25, 1.0, 3.7, 16.0][(case / 4) % 4];
            let flat = flatten(&p, FillRule::NonZero, level).expect("flattens");
            let (points, ends, q_max) = stored_with_own_counts(&p, &flat).expect("the same points");
            assert!(flat.points == points, "case {case}: the points");
            assert_eq!(flat.subpath_ends, ends, "case {case}: the subpaths");
            assert_eq!(flat.q_max, q_max, "case {case}: Q");
            longer += usize::from(curves > COUNTS_IN_PLACE);
            exact += usize::from(curves == COUNTS_IN_PLACE);
            many += usize::from(points.len() > 100 * (curves + 1));
        }
        assert!(
            longer > 100 && exact >= 100 && many > 50,
            "{longer} paths past the counts in place, {exact} at them, {many} of long curves"
        );
    }

    /// The stored segment count of `path` at `level`, each curve's n
    /// computed from its control points, with no limit applied.
    fn full_count(path: &Path, level: f64) -> u64 {
        let closed = |k: u64| if k >= 2 { k } else { 0 };
        let (mut total, mut k, mut current) = (0u64, 0u64, (0.0, 0.0));
        for cmd in &path.commands {
            match *cmd {
                PathCommand::MoveTo(p) => {
                    total += closed(k);
                    k = 1;
                    current = (p.x, p.y);
                }
                PathCommand::LineTo(p) => {
                    k += 1;
                    current = (p.x, p.y);
                }
                PathCommand::QuadTo(c, p) => {
                    let (c, p) = ((c.x, c.y), (p.x, p.y));
                    k += curve_n(curve_r(quad_m(current, c, p), level, K2));
                    current = p;
                }
                PathCommand::CubicTo(c1, c2, p) => {
                    let (c1, c2, p) = ((c1.x, c1.y), (c2.x, c2.y), (p.x, p.y));
                    k += curve_n(curve_r(cubic_m(current, c1, c2, p), level, K3));
                    current = p;
                }
                PathCommand::Close => {}
            }
        }
        total + closed(k)
    }

    /// Adds `n` curves to `p`, quadratic and cubic in turn, their counts
    /// differing from one to the next and growing with `size`.
    fn add_curves(p: &mut Path, n: usize, size: f64) {
        for i in 0..n {
            let v = (1 + i * i % 23) as f64 * size;
            let end = Point::new(i as f64, 1.0);
            if i % 2 == 0 {
                p.quad_to(Point::new(v, -v), end);
            } else {
                p.cubic_to(Point::new(-v, v), Point::new(v, v), end);
            }
        }
    }

    /// Lines and moves after the last curve, and moves that follow a move,
    /// a line or a curve with no close between, leave each curve its own
    /// count, on both sides of the counts held in place.
    #[test]
    fn kept_counts_among_lines_and_moves() {
        for curves in [1, COUNTS_IN_PLACE - 1, COUNTS_IN_PLACE, COUNTS_IN_PLACE + 9] {
            let mut lines_last = Path::new();
            lines_last.move_to(0.0, 0.0);
            add_curves(&mut lines_last, curves, 50.0);
            lines_last.line_to(7.0, 9.0).line_to(-3.0, 2.0);

            let mut moves_last = lines_last.clone();
            moves_last.move_to(5.0, 5.0).move_to(6.0, 6.0);

            let mut moves_between = Path::new();
            moves_between.move_to(1.0, 1.0).move_to(0.0, 0.0);
            add_curves(&mut moves_between, curves, 50.0);
            moves_between
                .move_to(2.0, 3.0)
                .move_to(4.0, 5.0)
                .line_to(8.0, 1.0)
                .move_to(9.0, 9.0);
            add_curves(&mut moves_between, curves, 70.0);

            for (what, path) in [
                ("lines last", &lines_last),
                ("moves last", &moves_last),
                ("moves between", &moves_between),
            ] {
                let flat = flatten(path, FillRule::NonZero, 1.0).expect("flattens");
                let (points, ends, q_max) =
                    stored_with_own_counts(path, &flat).expect("the same points");
                assert!(flat.points == points, "{curves} curves, {what}: the points");
                assert_eq!(flat.subpath_ends, ends, "{curves} curves, {what}");
                assert_eq!(flat.q_max, q_max, "{curves} curves, {what}");
                assert_eq!(
                    flat.segment_count() as u64,
                    full_count(path, 1.0),
                    "{curves} curves, {what}: the segments"
                );
            }
        }
    }

    /// F2's two refusals after more curves than the counts held in place:
    /// a total past 2^20 gives the full count, and one curve with r past
    /// 2^20 gives 2^20 + 1 whatever follows it.
    #[test]
    fn refused_after_the_counts_in_place() {
        const LIMIT: u64 = MAX_SEGMENTS_PER_FILL as u64;
        let mut long = Path::new();
        long.move_to(0.0, 0.0);
        add_curves(&mut long, COUNTS_IN_PLACE, 1e6);
        assert!(full_count(&long, 1.0) <= LIMIT, "the first 32 are allowed");
        assert!(flatten(&long, FillRule::NonZero, 1.0).is_ok());
        add_curves(&mut long, 8 * COUNTS_IN_PLACE, 1e8);
        let count = full_count(&long, 1.0);
        assert!(count > LIMIT, "{count}");
        assert_eq!(
            flatten(&long, FillRule::NonZero, 1.0).err(),
            Some(Error::TooManySegments {
                count: count as usize
            })
        );

        let mut wide = Path::new();
        wide.move_to(0.0, 0.0);
        add_curves(&mut wide, COUNTS_IN_PLACE + 9, 50.0);
        assert!(flatten(&wide, FillRule::NonZero, 1.0).is_ok());
        wide.quad_to(Point::new(1e13, 0.0), Point::new(0.0, 0.0));
        add_curves(&mut wide, 3, 50.0);
        assert_eq!(
            flatten(&wide, FillRule::NonZero, 1.0).err(),
            Some(Error::TooManySegments {
                count: MAX_SEGMENTS_PER_FILL + 1
            })
        );
    }

    /// The segments in the SPEC's order: subpaths in path order, the
    /// closing segment last, a one-vertex subpath giving none, and a
    /// zero-length segment kept.
    ///
    /// Mutation checked: omitting the closing segment fails here.
    #[test]
    fn segments_in_order() {
        let flat = FlatPath {
            rule: FillRule::EvenOdd,
            level: 1.0,
            bbox: [0.0; 4],
            origin: [0.0; 2],
            half_extent: 0.0,
            exp: 0,
            q_max: [3, 3],
            points: alloc::vec![[9, 9], [0, 0], [3, 0], [3, 0], [0, 3]],
            subpath_ends: alloc::vec![1, 5],
        };
        // A = 2^k·I, C = 0: each vertex is its q.
        let p = Placed {
            a: [1 << K, 0, 0, 1 << K],
            c: [0, 0],
        };
        let f = transform_flat(&flat, &p);
        assert_eq!(f.rule, FillRule::EvenOdd);
        assert_eq!(
            f.segments,
            [
                Segment::new(0, 0, 3, 0),
                Segment::new(3, 0, 3, 0),
                Segment::new(3, 0, 0, 3),
                Segment::new(0, 3, 0, 0),
            ]
        );
    }

    /// `vertex_wide` is the vertex rule: equal to `transform_point` on
    /// points and placements where that is exact, the floor and the tie
    /// included; and a bound past `u64::MAX` saturates.
    ///
    /// Mutation checked: `vertex_wide` without the tie term 2^(k−1)
    /// fails here.
    #[test]
    fn vertex_wide_is_the_vertex_rule() {
        let t = 1i64 << 38;
        let placements = [
            Placed {
                a: [1, 0, 0, 1],
                c: [t, -t],
            },
            Placed {
                a: [3 << 37, -(5 << 36), 7 << 35, 1 << 39],
                c: [-(9 << 40), 11 << 38],
            },
        ];
        for p in &placements {
            for q in [[0, 0], [-1, 0], [0, -1], [1000, -999], [-4097, 65_537]] {
                let v = transform_point(p, q);
                assert_eq!(vertex_wide(p, q), v.map(i128::from), "{p:?} {q:?}");
            }
        }
        let f = validate_flat(&FlatPath {
            rule: FillRule::NonZero,
            level: 1.0,
            bbox: [0.0; 4],
            origin: [0.0; 2],
            half_extent: 1.0,
            exp: 0,
            q_max: [1 << 29, 1 << 29],
            points: alloc::vec![[1 << 29, 0], [0, 1 << 29], [-(1 << 29), 0]],
            subpath_ends: alloc::vec![3],
        })
        .expect("valid");
        // L_x = 2^31, L_y = 2^30: ⌈3·2^69 / 2^44⌉ + ⌈3/16⌉ + 3·3.
        assert_eq!(piece_bound(&f, [1 << 39, 0, 0, 1 << 39]), (3 << 25) + 1 + 9);
        // Figures not from `validate_flat`, past any G6.
        let f = FlatFigures {
            lx: u64::MAX,
            ly: u64::MAX,
            ..f
        };
        assert_eq!(piece_bound(&f, [i64::MIN; 4]), u64::MAX);
        assert_eq!(item_bound(&f, [i64::MIN; 4]), u64::MAX);
    }

    /// G1 alone for the empty path; G2 before G3; G3 with t.
    ///
    /// Mutation checked: G3 computed without t fails the last assertion.
    #[test]
    fn place_checks() {
        let empty = flatten(&Path::new(), FillRule::NonZero, 1.0).expect("empty");
        let big = Transform::new(1e300, 0.0, 0.0, 1e300);
        assert_eq!(
            place(&empty, big, [1e300, 0.0]),
            Ok(Placed {
                a: [0; 4],
                c: [0; 2]
            })
        );
        assert_eq!(
            place(&empty, big, [f64::NAN, 0.0]),
            Err(Error::NonFiniteTransform)
        );

        let mut sq = Path::new();
        sq.move_to(0.0, 0.0)
            .line_to(2.0, 0.0)
            .line_to(2.0, 1.0)
            .close();
        let flat = flatten(&sq, FillRule::NonZero, 2.0).expect("flattens");
        let id = Transform::IDENTITY;
        assert!(place(&flat, id, [0.25, 0.0]).is_ok());
        assert_eq!(
            place(&flat, Transform::new(2.0, 0.0, 0.0, 2.0), [1e9, 0.0]),
            Err(Error::Refused(Refusal::Level))
        );
        // The corner x = 2 goes to 32768, and 32·32768 = 2^20 > 2^20 − 2.
        assert_eq!(
            place(&flat, id, [32766.0, 0.0]),
            Err(Error::Refused(Refusal::Range))
        );
    }
}
