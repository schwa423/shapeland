// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frozen copy of `spinext-core`'s one-shot preparation (section 3) as
//! it stood before step rs1 of design/011 restructured it: the test
//! oracle that the restructured `prepare` and `Preparer` are compared
//! with, output and errors bit for bit.
//!
//! The algorithm is `spinext-core/src/prepare.rs` at rs1-h, copied, not
//! called: one pass transforms and checks every point, one fused loop
//! counts, flattens, rounds and builds, and the segment and vertex lists
//! grow from empty. The only change is that the square root, `floor` and
//! `ceil` are `std`'s, where the crate has its own (`spinext-core` is
//! `no_std`); both are correctly rounded IEEE 754 operations, and `floor`
//! and `ceil` are exact on the values used here, so the results agree.
//!
//! Every f64 expression is written with the operations and the
//! parenthesization of the rule it cites. Rust never contracts a multiply
//! and an add into a fused multiply-add. Do not change this file to follow
//! later changes to `prepare`: its value as an oracle is that it does not
//! move.

use spinext_core::limits::{
    MAX_CONTROL_POINT_SUBPIXELS, MAX_PREPARED_COORDINATE, MAX_SEGMENTS_PER_FILL,
    SUBPIXELS_PER_PIXEL,
};
use spinext_core::{Error, Fill, PathCommand, Point, PreparedFill, Segment, Transform};

/// Prepares a fill (section 3) with the pre-rs1 algorithm: R9's grammar,
/// R17's transform check, every point transformed (R18) and checked
/// (R17) in command order, then one loop that flattens (R19), rounds and
/// deduplicates each vertex (R20) and counts segments (R21) as it goes.
/// The result equals `spinext_core::prepare` at rs1-h for every fill,
/// error values included.
pub fn prepare_reference(fill: &Fill) -> Result<PreparedFill, Error> {
    // R9.
    spinext_core::validate_path(&fill.path)?;
    let m = fill.transform;
    // R17: the four entries must be finite.
    if ![m.m00, m.m01, m.m10, m.m11].iter().all(|v| v.is_finite()) {
        return Err(Error::NonFiniteTransform);
    }

    // R18: transform every point, and R17: check each one, before any
    // flattening.
    let mut commands = Vec::with_capacity(fill.path.commands.len());
    for (index, cmd) in fill.path.commands.iter().enumerate() {
        let t = |p: Point| -> Result<(f64, f64), Error> {
            let q = transform(m, p);
            if in_range(q) {
                Ok(q)
            } else {
                Err(Error::ControlPointOutOfRange { command: index })
            }
        };
        commands.push(match *cmd {
            PathCommand::MoveTo(p) => Cmd::Move(t(p)?),
            PathCommand::LineTo(p) => Cmd::Line(t(p)?),
            PathCommand::QuadTo(c, p) => Cmd::Quad(t(c)?, t(p)?),
            PathCommand::CubicTo(c1, c2, p) => Cmd::Cubic(t(c1)?, t(c2)?, t(p)?),
            PathCommand::Close => Cmd::Close,
        });
    }

    let mut builder = Builder::default();
    // The current point, as a transformed f64 point (R19's P_0).
    let mut current = (0.0, 0.0);
    for cmd in commands {
        match cmd {
            Cmd::Move(p) => {
                builder.finish()?;
                builder.vertex(p)?;
                current = p;
            }
            Cmd::Line(p) => {
                builder.vertex(p)?;
                current = p;
            }
            Cmd::Quad(c, p) => {
                flatten_quad(current, c, p, |v| builder.vertex(v))?;
                current = p;
            }
            Cmd::Cubic(c1, c2, p) => {
                flatten_cubic(current, c1, c2, p, |v| builder.vertex(v))?;
                current = p;
            }
            // R9 allows only `MoveTo` after `Close`, which finishes the
            // subpath; finishing it here as well changes nothing.
            Cmd::Close => builder.finish()?,
        }
    }
    builder.finish()?;
    Ok(PreparedFill {
        segments: builder.segments,
        rule: fill.rule,
    })
}

/// A path command with its points transformed (R18) and checked (R17).
enum Cmd {
    Move((f64, f64)),
    Line((f64, f64)),
    Quad((f64, f64), (f64, f64)),
    Cubic((f64, f64), (f64, f64), (f64, f64)),
    Close,
}

/// R18: x' = (m00·x) + (m01·y), y' = (m10·x) + (m11·y).
fn transform(m: Transform, p: Point) -> (f64, f64) {
    ((m.m00 * p.x) + (m.m01 * p.y), (m.m10 * p.x) + (m.m11 * p.y))
}

/// R17: both coordinates finite, with |32·x| ≤ 2^20 and |32·y| ≤ 2^20, the
/// products computed in f64. A NaN fails the comparison.
fn in_range((x, y): (f64, f64)) -> bool {
    let sub = f64::from(SUBPIXELS_PER_PIXEL);
    [x, y]
        .iter()
        .all(|&v| v.is_finite() && (sub * v).abs() <= MAX_CONTROL_POINT_SUBPIXELS)
}

/// R19: the segment count for a quadratic,
/// n = max(1, ceil(sqrt(m·4))) with m = sqrt((ux·ux) + (uy·uy)).
fn quad_count(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) -> usize {
    let ux = (p0.0 - (2.0 * p1.0)) + p2.0;
    let uy = (p0.1 - (2.0 * p1.1)) + p2.1;
    let m = ((ux * ux) + (uy * uy)).sqrt();
    wang_count((m * 4.0).sqrt())
}

/// R19: the segment count for a cubic, n = max(1, ceil(sqrt(m·12))) with
/// m the larger of the lengths of u and v.
fn cubic_count(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64)) -> usize {
    let ux = (p0.0 - (2.0 * p1.0)) + p2.0;
    let uy = (p0.1 - (2.0 * p1.1)) + p2.1;
    let vx = (p1.0 - (2.0 * p2.0)) + p3.0;
    let vy = (p1.1 - (2.0 * p2.1)) + p3.1;
    let mu = ((ux * ux) + (uy * uy)).sqrt();
    let mv = ((vx * vx) + (vy * vy)).sqrt();
    // R19: max of two non-negative finite values; which one is taken when
    // they are equal does not matter.
    let m = if mu >= mv { mu } else { mv };
    wang_count((m * 12.0).sqrt())
}

/// R19: max(1, ceil(r)). Within R17's limits r < 1492, so the count is
/// small and `ceil` is exact.
fn wang_count(r: f64) -> usize {
    (r.ceil() as i64).max(1) as usize
}

/// R19: R19's t = f64(i) / f64(n) and mt = 1 − t.
fn parameter(i: usize, n: usize) -> (f64, f64) {
    let t = (i as f64) / (n as f64);
    (t, 1.0 - t)
}

/// R19: flattens a quadratic from `p0` (the current point), passing
/// P_1 ... P_n to `emit`; P_n is the end point itself, not evaluated.
fn flatten_quad(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    mut emit: impl FnMut((f64, f64)) -> Result<(), Error>,
) -> Result<(), Error> {
    let n = quad_count(p0, p1, p2);
    for i in 1..n {
        let (t, mt) = parameter(i, n);
        // R19: a = mt·mt, b = (2·mt)·t, c = t·t.
        let a = mt * mt;
        let b = (2.0 * mt) * t;
        let c = t * t;
        // R19: P_i = ((a·x0) + (b·x1)) + (c·x2), likewise for y.
        let x = ((a * p0.0) + (b * p1.0)) + (c * p2.0);
        let y = ((a * p0.1) + (b * p1.1)) + (c * p2.1);
        emit((x, y))?;
    }
    emit(p2)
}

/// R19: flattens a cubic from `p0` (the current point), passing
/// P_1 ... P_n to `emit`; P_n is the end point itself, not evaluated.
fn flatten_cubic(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    mut emit: impl FnMut((f64, f64)) -> Result<(), Error>,
) -> Result<(), Error> {
    let n = cubic_count(p0, p1, p2, p3);
    for i in 1..n {
        let (t, mt) = parameter(i, n);
        // R19: a = (mt·mt)·mt, b = ((3·mt)·mt)·t, c = ((3·mt)·t)·t,
        // d = (t·t)·t.
        let a = (mt * mt) * mt;
        let b = ((3.0 * mt) * mt) * t;
        let c = ((3.0 * mt) * t) * t;
        let d = (t * t) * t;
        // R19: P_i = (((a·x0) + (b·x1)) + (c·x2)) + (d·x3), likewise for y.
        let x = (((a * p0.0) + (b * p1.0)) + (c * p2.0)) + (d * p3.0);
        let y = (((a * p0.1) + (b * p1.1)) + (c * p2.1)) + (d * p3.1);
        emit((x, y))?;
    }
    emit(p3)
}

/// R20: the integer nearest to v·32, ties toward +∞, computed exactly as
/// r = floor(s), f = s − r, r + 1 if f ≥ 0.5 else r.
///
/// `v` is finite with |32·v| ≤ 2^20 plus rounding error, so s is far
/// inside the range where `floor` and the conversion to i64 are exact.
fn round_subpixel(v: f64) -> i64 {
    // R20: s = v·32, exact in f64 (a power-of-two scaling).
    let s = v * f64::from(SUBPIXELS_PER_PIXEL);
    let r = s.floor() as i64;
    // R20: f = s − r; see `spinext-core`'s `round_subpixel` for why the
    // comparison is decided as with the exact f.
    let f = s - (r as f64);
    if f >= 0.5 { r + 1 } else { r }
}

/// The segments of the finished subpaths (R21) and the rounded vertices
/// of the subpath being built (R20). Consecutive equal vertices are stored
/// once; each stored vertex after the first adds a segment of nonzero
/// length, so R21 is checked as the fill is built.
#[derive(Default)]
struct Builder {
    segments: Vec<Segment>,
    vertices: Vec<(i32, i32)>,
}

impl Builder {
    /// R20: rounds a point of the subpath to the subpixel grid and checks
    /// it against |X|, |Y| ≤ 2^20; then R21 against the segments the fill
    /// is now certain to have.
    fn vertex(&mut self, (x, y): (f64, f64)) -> Result<(), Error> {
        let (rx, ry) = (round_subpixel(x), round_subpixel(y));
        let limit = i64::from(MAX_PREPARED_COORDINATE);
        if rx.abs() > limit || ry.abs() > limit {
            return Err(Error::PreparedVertexOutOfRange { x: rx, y: ry });
        }
        // In range, so the conversions are exact.
        let v = (rx as i32, ry as i32);
        if self.vertices.last() == Some(&v) {
            return Ok(());
        }
        self.vertices.push(v);
        // R21: the bound grows by one per stored vertex, so it first
        // exceeds the limit at exactly limit + 1.
        let at_least = self.segments.len() + (self.vertices.len() - 1);
        if at_least > MAX_SEGMENTS_PER_FILL {
            return Err(Error::TooManySegments { count: at_least });
        }
        Ok(())
    }

    /// R20: appends the closed polygon v_0 → ... → v_{k−1} → v_0, dropping
    /// segments whose end points are equal, and empties the subpath. R22:
    /// no vertices, one vertex, or vertices all equal give no segments.
    /// Then R21 on all segments so far.
    fn finish(&mut self) -> Result<(), Error> {
        let k = self.vertices.len();
        for i in 0..k {
            let (x0, y0) = self.vertices[i];
            let (x1, y1) = self.vertices[(i + 1) % k];
            if (x0, y0) != (x1, y1) {
                self.segments.push(Segment::new(x0, y0, x1, y1));
            }
        }
        self.vertices.clear();
        // R21: `vertex()` kept the open segments within the limit, so
        // the closing segment takes the count to at most limit + 1.
        if self.segments.len() > MAX_SEGMENTS_PER_FILL {
            return Err(Error::TooManySegments {
                count: self.segments.len(),
            });
        }
        Ok(())
    }
}
