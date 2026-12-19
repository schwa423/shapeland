// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An independent reference of the second preparation, R19b of
//! `spinext/SPEC.md`: flattening at a level (F1 to F6), placing under
//! (M, t) (G1 to G7), the vertex rule and the prepared fill's segments
//! in R19b's order.
//!
//! Written by the test agent from the SPEC's text alone, without
//! reading `spinext-core`'s `flat` module, in the manner of
//! `spinext-metal/tests/gpu_xform.rs`'s reference: the integers of a
//! placed fill are `i128`, each vertex is floor((S + 2^38) / 2^39) by
//! Euclidean division of the exact S, and any intermediate of the vertex
//! rule at or beyond 2^63 in magnitude panics. The flattener is its own,
//! R19's formulas on the untransformed control points. The only
//! `spinext-core` function called is R9's `validate_path`.
//!
//! Every f64 expression is written with the operations and the
//! parenthesization of the rule it cites; Rust never contracts a multiply
//! and an add into a fused multiply-add. `std`'s square root and `floor`
//! are the correctly rounded IEEE 754 operations section 3 allows.
//!
//! Where a choice rests on one sentence of R19b, a comment quotes it.
//!
//! [`budget_ratio`] also checks, in double-double, each vertex before
//! rounding (S / 2^44 px) against the exact transform of its unrounded
//! stored vertex within the fill's budget ε, as the testing plan asks.

use spinext_core::{Error, FillRule, Path, PathCommand, PathGrammarError, Point, Segment};

/// K2 = the f64 nearest 64/15, by its bits (R19b).
pub const K2: f64 = f64::from_bits(0x4011_1111_1111_1111);
/// K3 = the f64 nearest 64/5, by its bits (R19b).
pub const K3: f64 = f64::from_bits(0x4029_9999_9999_999A);
/// R = the f64 nearest √2, times 2^−29, by its bits (R19b).
pub const R: f64 = f64::from_bits(0x3E26_A09E_667F_3BCD);
/// The shift k, fixed at 39 (R19b G5).
pub const SHIFT: u32 = 39;
/// F2's limits: r ≤ 2^20 per curve, and at most 2^20 stored segments.
pub const LIMIT: usize = 1 << 20;

/// 2^j as an f64, for j in −1022..1023 (R19b: "2^j denotes the f64 of
/// that value").
pub fn p2(j: i32) -> f64 {
    assert!(
        (-1022..=1023).contains(&j),
        "2^{j} outside the normal range"
    );
    f64::from_bits(((1023 + j) as u64) << 52)
}

/// rnd(v): R20's rounding of an f64 to the nearest integer, ties toward
/// +∞: r = floor(v), f = v − r (exact), r + 1 if f ≥ 0.5 else r. An
/// integer valued f64.
///
/// A non-finite v gives a non-finite result. G5 checks its own inputs:
/// "Every f64 given to rnd here must be finite" (R19b G5), a refusal
/// (matrix).
pub fn rnd(v: f64) -> f64 {
    let r = v.floor();
    let f = v - r;
    if f >= 0.5 { r + 1.0 } else { r }
}

/// An integer valued f64 as `i128`, when finite and below 2^126.
fn int(v: f64) -> Option<i128> {
    (v.is_finite() && v.abs() < p2(126)).then_some(v as i128)
}

// ------------------------------------------------------------ flattening

/// A flatten error (R19b F1, F2, F5). Each is an error of `flatten`, as
/// R7 means it, not a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatError {
    /// F1: the path is invalid (R9).
    Grammar {
        /// Index of the first offending command.
        command: usize,
        /// What is wrong with it.
        error: PathGrammarError,
    },
    /// F1: s is not finite, or s ≤ 0.
    Level,
    /// F1: a coordinate of this command is not finite (the first such
    /// command).
    NonFinitePoint {
        /// Index of the command.
        command: usize,
    },
    /// F2: this curve's r is not at most 2^20 (the first such curve).
    /// "A curve that fails r ≤ 2^20 is R21's error of too many
    /// segments" (R19b F2): it is of the same kind as `TooManySegments`,
    /// and conformance compares only the kind
    /// (`flat::ErrorClass::TooManySegments`). The reference keeps the
    /// command so that its own tests can see F2's order.
    CurveCount {
        /// Index of the curve's command.
        command: usize,
    },
    /// F2: the stored segment count exceeds 2^20 (R21).
    TooManySegments {
        /// The stored segment count, exact.
        count: usize,
    },
    /// F5: h ≠ 0 and not 2^−960 ≤ h < 2^960; or F6: a stored vertex
    /// with a non-finite coordinate ("the error is F5's", R19b F6).
    Extent,
}

/// The figures of a flattened path with a box (F3 to F5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figures {
    /// x_min, x_max, y_min, y_max (F3).
    pub bbox: [f64; 4],
    /// o (F4).
    pub origin: [f64; 2],
    /// h (F4).
    pub h: f64,
    /// e (F5).
    pub e: i32,
}

/// A path flattened at a level by the reference.
#[derive(Clone, Debug, PartialEq)]
pub struct RefFlat {
    /// The fill rule, carried along.
    pub rule: FillRule,
    /// The level s.
    pub level: f64,
    /// F3 to F5; `None` for the empty path: "An empty path has no box
    /// and no stored vertices, and no origin, half-extent or exponent"
    /// (R19b F3). Checks do not compare them for it.
    pub figures: Option<Figures>,
    /// Q_x, Q_y (F6; 0 if no stored point).
    pub q_max: [u32; 2],
    /// The stored points q, subpaths in order.
    pub points: Vec<[i32; 2]>,
    /// The stored vertices P as R19's formulas evaluate them, before
    /// F6's rounding and clamp, one per point. A curve's P_i can lie
    /// outside the box.
    pub unrounded: Vec<[f64; 2]>,
    /// One past each subpath's last point. Every subpath (every `MoveTo`)
    /// has an entry, a single-vertex one included.
    pub subpath_ends: Vec<u32>,
}

impl RefFlat {
    /// The stored segment count: k per subpath of k ≥ 2 vertices (F2).
    pub fn segment_count(&self) -> usize {
        let mut start = 0usize;
        let mut n = 0usize;
        for &end in &self.subpath_ends {
            let k = end as usize - start;
            if k >= 2 {
                n += k;
            }
            start = end as usize;
        }
        n
    }
}

/// The points of a command, end point last.
fn command_points(cmd: &PathCommand) -> Vec<Point> {
    match *cmd {
        PathCommand::MoveTo(p) | PathCommand::LineTo(p) => vec![p],
        PathCommand::QuadTo(c, p) => vec![c, p],
        PathCommand::CubicTo(c1, c2, p) => vec![c1, c2, p],
        PathCommand::Close => vec![],
    }
}

/// R19's m for a quadratic from (x0, y0) with control points (x1, y1),
/// (x2, y2).
fn quad_m(p0: Point, p1: Point, p2_: Point) -> f64 {
    let ux = (p0.x - (2.0 * p1.x)) + p2_.x;
    let uy = (p0.y - (2.0 * p1.y)) + p2_.y;
    ((ux * ux) + (uy * uy)).sqrt()
}

/// R19's m for a cubic.
fn cubic_m(p0: Point, p1: Point, p2_: Point, p3: Point) -> f64 {
    let ux = (p0.x - (2.0 * p1.x)) + p2_.x;
    let uy = (p0.y - (2.0 * p1.y)) + p2_.y;
    let vx = (p1.x - (2.0 * p2_.x)) + p3.x;
    let vy = (p1.y - (2.0 * p2_.y)) + p3.y;
    let a = ((ux * ux) + (uy * uy)).sqrt();
    let b = ((vx * vx) + (vy * vy)).sqrt();
    if a >= b { a } else { b }
}

/// F2's r = sqrt((m·s)·K).
pub fn curve_r(m: f64, s: f64, k: f64) -> f64 {
    ((m * s) * k).sqrt()
}

/// F2's n for an r that passed r ≤ 2^20: max(1, ceil(r)).
fn curve_n(r: f64) -> usize {
    (r.ceil() as usize).max(1)
}

/// R19's P_i (0 < i < n) of a quadratic, untransformed.
fn quad_point(p0: Point, p1: Point, p2_: Point, i: usize, n: usize) -> [f64; 2] {
    let t = (i as f64) / (n as f64);
    let mt = 1.0 - t;
    let a = mt * mt;
    let b = (2.0 * mt) * t;
    let c = t * t;
    [
        ((a * p0.x) + (b * p1.x)) + (c * p2_.x),
        ((a * p0.y) + (b * p1.y)) + (c * p2_.y),
    ]
}

/// R19's P_i (0 < i < n) of a cubic, untransformed.
fn cubic_point(p0: Point, p1: Point, p2_: Point, p3: Point, i: usize, n: usize) -> [f64; 2] {
    let t = (i as f64) / (n as f64);
    let mt = 1.0 - t;
    let a = (mt * mt) * mt;
    let b = ((3.0 * mt) * mt) * t;
    let c = ((3.0 * mt) * t) * t;
    let d = (t * t) * t;
    [
        (((a * p0.x) + (b * p1.x)) + (c * p2_.x)) + (d * p3.x),
        (((a * p0.y) + (b * p1.y)) + (c * p2_.y)) + (d * p3.y),
    ]
}

/// Flattens a path at level s (R19b F1 to F6), checks in order, the
/// first that fails giving the error.
// The negated comparisons are deliberate: NaN and ∞ must fail them.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn flatten_ref(path: &Path, rule: FillRule, s: f64) -> Result<RefFlat, FlatError> {
    // F1: "The path must be valid (R9); then s must be finite and s > 0;
    // then every coordinate of every command must be finite." The
    // grammar's error names the first offending command, the
    // coordinates' the first command with a non-finite coordinate.
    if let Err(e) = spinext_core::validate_path(path) {
        match e {
            Error::PathGrammar { command, error } => {
                return Err(FlatError::Grammar { command, error });
            }
            other => panic!("validate_path gave {other:?}"),
        }
    }
    if !(s.is_finite() && s > 0.0) {
        return Err(FlatError::Level);
    }
    for (command, cmd) in path.commands.iter().enumerate() {
        if command_points(cmd)
            .iter()
            .any(|p| !(p.x.is_finite() && p.y.is_finite()))
        {
            return Err(FlatError::NonFinitePoint { command });
        }
    }

    // F2: "For each curve, in path order", r ≤ 2^20; "After every
    // curve's r has been checked, the path's stored segment count must
    // be at most 2^20 (R21)." The count carried is the exact stored
    // segment count; "Which count the error of too many segments carries
    // is not specified".
    let mut ns = vec![0usize; path.commands.len()];
    let mut cur = Point::default();
    for (command, cmd) in path.commands.iter().enumerate() {
        match *cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => cur = p,
            PathCommand::QuadTo(c, p) => {
                let r = curve_r(quad_m(cur, c, p), s, K2);
                // Written so that NaN and ∞ fail.
                if !(r <= p2(20)) {
                    return Err(FlatError::CurveCount { command });
                }
                ns[command] = curve_n(r);
                cur = p;
            }
            PathCommand::CubicTo(c1, c2, p) => {
                let r = curve_r(cubic_m(cur, c1, c2, p), s, K3);
                if !(r <= p2(20)) {
                    return Err(FlatError::CurveCount { command });
                }
                ns[command] = curve_n(r);
                cur = p;
            }
            PathCommand::Close => {}
        }
    }
    let mut ends = Vec::new();
    let mut count = 0usize;
    let mut segments = 0usize;
    for (command, cmd) in path.commands.iter().enumerate() {
        match cmd {
            PathCommand::MoveTo(_) => {
                if count > 0 {
                    ends.push(count);
                }
                count += 1;
            }
            PathCommand::LineTo(_) => count += 1,
            PathCommand::QuadTo(..) | PathCommand::CubicTo(..) => count += ns[command],
            PathCommand::Close => {}
        }
    }
    if count > 0 {
        ends.push(count);
    }
    let mut start = 0;
    for &end in &ends {
        let k = end - start;
        if k >= 2 {
            segments += k;
        }
        start = end;
    }
    if segments > LIMIT {
        return Err(FlatError::TooManySegments { count: segments });
    }

    // F3. Box over every point of every command.
    let all: Vec<Point> = path.commands.iter().flat_map(command_points).collect();
    if all.is_empty() {
        return Ok(RefFlat {
            rule,
            level: s,
            figures: None,
            q_max: [0, 0],
            points: Vec::new(),
            unrounded: Vec::new(),
            subpath_ends: Vec::new(),
        });
    }
    let mut bbox = [all[0].x, all[0].x, all[0].y, all[0].y];
    for p in &all {
        bbox[0] = if p.x < bbox[0] { p.x } else { bbox[0] };
        bbox[1] = if p.x > bbox[1] { p.x } else { bbox[1] };
        bbox[2] = if p.y < bbox[2] { p.y } else { bbox[2] };
        bbox[3] = if p.y > bbox[3] { p.y } else { bbox[3] };
    }
    // F4.
    let o = [
        (bbox[0] * 0.5) + (bbox[1] * 0.5),
        (bbox[2] * 0.5) + (bbox[3] * 0.5),
    ];
    let h = [
        bbox[1] - o[0],
        o[0] - bbox[0],
        bbox[3] - o[1],
        o[1] - bbox[2],
    ]
    .into_iter()
    .fold(0.0f64, |a, b| if b > a { b } else { a });
    // F5.
    let e = if h == 0.0 {
        0
    } else {
        if !(p2(-960) <= h && h < p2(960)) {
            return Err(FlatError::Extent);
        }
        let mut big_e = -959;
        while !(h < p2(big_e)) {
            big_e += 1;
        }
        assert!(p2(big_e - 1) <= h && h < p2(big_e));
        big_e - 29
    };

    // F2's stored vertices, then F6.
    let mut unrounded = Vec::with_capacity(count);
    let mut cur = Point::default();
    for (command, cmd) in path.commands.iter().enumerate() {
        match *cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => {
                unrounded.push([p.x, p.y]);
                cur = p;
            }
            PathCommand::QuadTo(c, p) => {
                let n = ns[command];
                for i in 1..n {
                    unrounded.push(quad_point(cur, c, p, i, n));
                }
                unrounded.push([p.x, p.y]);
                cur = p;
            }
            PathCommand::CubicTo(c1, c2, p) => {
                let n = ns[command];
                for i in 1..n {
                    unrounded.push(cubic_point(cur, c1, c2, p, i, n));
                }
                unrounded.push([p.x, p.y]);
                cur = p;
            }
            PathCommand::Close => {}
        }
    }
    assert_eq!(unrounded.len(), count);
    // F6: "both coordinates of every stored vertex P must be finite (the
    // error is F5's)". R19's sums of finite products can overflow only in
    // principle: no finite input that passes F2 and F5 reaches it.
    if unrounded
        .iter()
        .any(|v| !(v[0].is_finite() && v[1].is_finite()))
    {
        return Err(FlatError::Extent);
    }
    // "q_x = min(max(g_x(P_x), g_x(x_min)), g_x(x_max))", q_y likewise.
    // g(v) is an f64 operation then rnd; for a finite P it can be ±∞ (a
    // coordinate huge beside 2^e), which the clamp brings to the edge.
    let scale = p2(-e);
    let g = |v: f64, i: usize| rnd((v - o[i]) * scale);
    let lo = [g(bbox[0], 0), g(bbox[2], 1)];
    let hi = [g(bbox[1], 0), g(bbox[3], 1)];
    let mut q_max = [0u32; 2];
    let points: Vec<[i32; 2]> = unrounded
        .iter()
        .map(|v| {
            let mut q = [0i32; 2];
            for i in 0..2 {
                let r = g(v[i], i).max(lo[i]).min(hi[i]);
                // "|q_x|, |q_y| ≤ 2^29 by F5" (R19b, informative): the
                // edges are within 2^29, so the reference asserts it.
                assert!(
                    r.is_finite() && r.abs() <= p2(29),
                    "a stored coordinate {r} outside ±2^29"
                );
                q[i] = r as i32;
                q_max[i] = q_max[i].max(q[i].unsigned_abs());
            }
            q
        })
        .collect();
    Ok(RefFlat {
        rule,
        level: s,
        figures: Some(Figures {
            bbox,
            origin: o,
            h,
            e,
        }),
        q_max,
        points,
        unrounded,
        subpath_ends: ends.into_iter().map(|v| v as u32).collect(),
    })
}

// --------------------------------------------------------------- placing

/// A refusal (R19b G2 to G7): the fill is not in error and may be
/// prepared by R19 instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Refusal {
    /// G2: ‖M‖_F > s.
    Level,
    /// G3: a box corner under (M, t) outside 2^20 − 2 subpixels.
    Range,
    /// G4: Σ_0 or Σ_1 above 2^36.
    Origin,
    /// G5: some |A_ij| not below 2^62.
    Matrix,
    /// G6: a row sum not below 2^63.
    Rows,
    /// G7: ε > 2^−8.
    Budget,
}

/// What placing gives besides the integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceError {
    /// G1: an entry of M or t is not finite (an error).
    NonFiniteTransform,
    /// G2 to G7.
    Refused(Refusal),
}

/// A placed fill by the reference: A (A00, A01, A10, A11) and C (C_x,
/// C_y), k = 39, with G2's, G4's and G7's figures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RefPlaced {
    /// A00, A01, A10, A11.
    pub a: [i128; 4],
    /// C_x, C_y.
    pub c: [i128; 2],
    /// ‖M‖_F (G2).
    pub frob: f64,
    /// Σ (G4).
    pub sigma: f64,
    /// ε (G7).
    pub eps: f64,
}

/// Every condition of G1 to G7 evaluated on its own, not stopping at the
/// first failure (for the inference tests). `g6` is `None` when A or C is
/// not an integer below 2^126.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Checks {
    /// G1 holds.
    pub g1: bool,
    /// G2 holds.
    pub g2: bool,
    /// G3 holds.
    pub g3: bool,
    /// G4 holds.
    pub g4: bool,
    /// G5 holds.
    pub g5: bool,
    /// G6 holds (when computable).
    pub g6: Option<bool>,
    /// G7 holds.
    pub g7: bool,
    /// The integers, when computable.
    pub placed: Option<RefPlaced>,
    /// The two row sums, when computable.
    pub rows: Option<[i128; 2]>,
}

/// G6's row sum: |A_i0|·Q_x + |A_i1|·Q_y + |C_i| + 2^(k−1), exactly.
pub fn row_sum(a0: i128, a1: i128, c: i128, q_max: [u32; 2]) -> i128 {
    a0.abs() * i128::from(q_max[0])
        + a1.abs() * i128::from(q_max[1])
        + c.abs()
        + (1i128 << (SHIFT - 1))
}

/// ‖M‖_F = sqrt(((m00·m00) + (m01·m01)) + ((m10·m10) + (m11·m11))) (G2).
pub fn frobenius(m: [f64; 4]) -> f64 {
    (((m[0] * m[0]) + (m[1] * m[1])) + ((m[2] * m[2]) + (m[3] * m[3]))).sqrt()
}

/// Evaluates G1 to G7 for a flattened path with a box.
///
/// # Panics
///
/// For the empty path (no figures).
pub fn checks(flat: &RefFlat, m: [f64; 4], t: [f64; 2]) -> Checks {
    let fig = flat.figures.expect("checks need a box");
    let k = SHIFT as i32;
    // G1.
    let g1 = m.iter().chain(&t).all(|v| v.is_finite());
    // G2.
    let frob = frobenius(m);
    let g2 = frob <= flat.level;
    // G3: each corner (x, y) of the box.
    let [x_min, x_max, y_min, y_max] = fig.bbox;
    let bound = p2(20) - 2.0;
    let g3 = [
        (x_min, y_min),
        (x_min, y_max),
        (x_max, y_min),
        (x_max, y_max),
    ]
    .iter()
    .all(|&(x, y)| {
        let xp = ((m[0] * x) + (m[1] * y)) + t[0];
        let yp = ((m[2] * x) + (m[3] * y)) + t[1];
        xp.is_finite() && yp.is_finite() && (32.0 * xp).abs() <= bound && (32.0 * yp).abs() <= bound
    });
    // G4.
    let o = fig.origin;
    let s0 = ((m[0] * o[0]).abs() + (m[1] * o[1]).abs()) + t[0].abs();
    let s1 = ((m[2] * o[0]).abs() + (m[3] * o[1]).abs()) + t[1].abs();
    let g4 = s0 <= p2(36) && s1 <= p2(36);
    let sigma = if s0 >= s1 { s0 } else { s1 };
    // G5: each |A_ij| < 2^62, and "Every f64 given to rnd here must be
    // finite".
    let scale_a = p2(fig.e + 5 + k);
    let a_in = m.map(|v| v * scale_a);
    let af = a_in.map(rnd);
    let xo = ((m[0] * o[0]) + (m[1] * o[1])) + t[0];
    let yo = ((m[2] * o[0]) + (m[3] * o[1])) + t[1];
    let c_in = [xo * p2(5 + k), yo * p2(5 + k)];
    let cf = c_in.map(rnd);
    let g5 = a_in.iter().chain(&c_in).all(|v| v.is_finite()) && af.iter().all(|v| v.abs() < p2(62));
    // G7: "each product and sum an f64 operation evaluated as written";
    // 2^−(k+6) is 2^−45, and ‖M‖_F is G2's value.
    let eps = ((((frob * fig.h) * R) + p2(25 - k)) + p2(-(k + 6))) + (p2(-50) * sigma);
    let g7 = eps <= p2(-8);
    // G6, exactly.
    let ints = (af.map(int), cf.map(int));
    let (placed, rows, g6) = match ints {
        ([Some(a0), Some(a1), Some(a2), Some(a3)], [Some(cx), Some(cy)]) => {
            let a = [a0, a1, a2, a3];
            let rows = [
                row_sum(a0, a1, cx, flat.q_max),
                row_sum(a2, a3, cy, flat.q_max),
            ];
            let lim = 1i128 << 63;
            (
                Some(RefPlaced {
                    a,
                    c: [cx, cy],
                    frob,
                    sigma,
                    eps,
                }),
                Some(rows),
                Some(rows[0] < lim && rows[1] < lim),
            )
        }
        _ => (None, None, None),
    };
    Checks {
        g1,
        g2,
        g3,
        g4,
        g5,
        g6,
        g7,
        placed,
        rows,
    }
}

/// Places a flattened path under (M, t) (R19b G1 to G7), checks in order;
/// the first that fails is the error or refusal. `Ok(None)` for the empty
/// path.
///
/// "An empty path is checked by G1 only and gives no segments" (R19b
/// placing): any finite (M, t) is accepted, with no integers.
pub fn place_ref(
    flat: &RefFlat,
    m: [f64; 4],
    t: [f64; 2],
) -> Result<Option<RefPlaced>, PlaceError> {
    if !m.iter().chain(&t).all(|v| v.is_finite()) {
        return Err(PlaceError::NonFiniteTransform);
    }
    if flat.figures.is_none() {
        return Ok(None);
    }
    let c = checks(flat, m, t);
    let refuse = |r| Err(PlaceError::Refused(r));
    if !c.g2 {
        return refuse(Refusal::Level);
    }
    if !c.g3 {
        return refuse(Refusal::Range);
    }
    if !c.g4 {
        return refuse(Refusal::Origin);
    }
    if !c.g5 {
        return refuse(Refusal::Matrix);
    }
    match c.g6 {
        Some(true) => {}
        Some(false) => return refuse(Refusal::Rows),
        None => panic!("G5 passed but A or C is not an integer below 2^126: {c:?}"),
    }
    if !c.g7 {
        return refuse(Refusal::Budget);
    }
    Ok(c.placed)
}

// ---------------------------------------------------------- the vertices

/// The vertex rule exactly: S = (A_i0·q_x + A_i1·q_y) + C_i and
/// X = floor((S + 2^38) / 2^39) by Euclidean division. Returns (X, Y) and
/// (S_x, S_y).
///
/// # Panics
///
/// If any intermediate (each product, each partial sum, S + 2^38) is not
/// below 2^63 in magnitude, or a vertex is outside i32.
pub fn vertex_ref(p: &RefPlaced, q: [i32; 2]) -> ([i32; 2], [i128; 2]) {
    let lim = 1i128 << 63;
    let half = 1i128 << (SHIFT - 1);
    let unit = 1i128 << SHIFT;
    let (qx, qy) = (i128::from(q[0]), i128::from(q[1]));
    let mut x = [0i32; 2];
    let mut s = [0i128; 2];
    for r in 0..2 {
        let p0 = p.a[2 * r] * qx;
        let p1 = p.a[2 * r + 1] * qy;
        let s01 = p0 + p1;
        let sr = s01 + p.c[r];
        let shifted = sr + half;
        for v in [p0, p1, s01, sr, shifted] {
            assert!(v.abs() < lim, "an intermediate {v} of {p:?} at {q:?}");
        }
        x[r] = i32::try_from(shifted.div_euclid(unit)).expect("a vertex within i32");
        s[r] = sr;
    }
    (x, s)
}

/// Every vertex of a placed path, one per stored point.
pub fn vertices_ref(flat: &RefFlat, p: &RefPlaced) -> Vec<[i32; 2]> {
    flat.points.iter().map(|&q| vertex_ref(p, q).0).collect()
}

/// The prepared fill's segments in R19b's order: "subpaths in path
/// order, and for a subpath with vertices v_0, ..., v_{k−1} the segments
/// v_0 → v_1, ..., v_{k−2} → v_{k−1}, then v_{k−1} → v_0", zero-length
/// segments kept. Conformance compares them in this order (R47 item 1).
pub fn segments_ref(flat: &RefFlat, vertices: &[[i32; 2]]) -> Vec<Segment> {
    let mut out = Vec::with_capacity(flat.segment_count());
    let mut start = 0usize;
    for &end in &flat.subpath_ends {
        let end = end as usize;
        let v = &vertices[start..end];
        if v.len() >= 2 {
            for i in 0..v.len() {
                let a = v[i];
                let b = v[(i + 1) % v.len()];
                out.push(Segment::new(a[0], a[1], b[0], b[1]));
            }
        }
        start = end;
    }
    out
}

// ------------------------------------------------------ the error budget

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    (p, a.mul_add(b, -p))
}

/// (m_i0·P_x + m_i1·P_y) + t_i, the exact real value as a double-double.
fn exact_row(m0: f64, m1: f64, t: f64, p: [f64; 2]) -> (f64, f64) {
    let (h0, l0) = two_prod(m0, p[0]);
    let (h1, l1) = two_prod(m1, p[1]);
    let (s, e) = two_sum(h0, h1);
    let (s2, e2) = two_sum(s, t);
    two_sum(s2, ((l0 + l1) + e) + e2)
}

/// An i128 times 2^j as a double-double.
fn dd_of(v: i128, j: i32) -> (f64, f64) {
    let hi = v as f64;
    let lo = (v - hi as i128) as f64;
    (hi * p2(j), lo * p2(j))
}

/// For every stored vertex of a placed fill, the distance (px) between
/// the vertex before rounding, S / 2^(k+5), and the exact transform
/// M·P + t of its unrounded stored vertex P clamped to the box per axis,
/// in double-double. g is nondecreasing, so F6's q is g of the clamped P.
/// Returns the largest ratio of that distance to the fill's ε.
///
/// # Panics
///
/// If a distance exceeds ε (beyond the double-double's own error).
pub fn budget_ratio(flat: &RefFlat, m: [f64; 4], t: [f64; 2], p: &RefPlaced) -> f64 {
    let k = SHIFT as i32;
    let [x_min, x_max, y_min, y_max] = flat.figures.expect("a placed fill has a box").bbox;
    let mut worst = 0.0f64;
    for (q, pv) in flat.points.iter().zip(&flat.unrounded) {
        let (_, s) = vertex_ref(p, *q);
        let pv = [pv[0].max(x_min).min(x_max), pv[1].max(y_min).min(y_max)];
        let ex = [
            exact_row(m[0], m[1], t[0], pv),
            exact_row(m[2], m[3], t[1], pv),
        ];
        let d = [0, 1].map(|r| {
            let v = dd_of(s[r], -(k + 5));
            (v.0 - ex[r].0) + (v.1 - ex[r].1)
        });
        let err = d[0].hypot(d[1]);
        assert!(
            err <= p.eps * (1.0 + 1e-9) + 1e-15,
            "a vertex {err} px from the exact transform, above ε = {} (q {q:?}, P {pv:?}, M {m:?}, t {t:?})",
            p.eps
        );
        worst = worst.max(err / p.eps);
    }
    worst
}
