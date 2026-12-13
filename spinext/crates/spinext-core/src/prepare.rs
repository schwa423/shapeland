// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shared preparation function of `SPEC.md` section 3, which every
//! implementation calls rather than writing its own.
//!
//! Every f64 expression below is written with the operations and the
//! parenthesization of the rule it cites, so that the compiler evaluates
//! it in that order. Rust never contracts a multiply and an add into a
//! fused multiply-add, and every f64 operation used here is correctly
//! rounded binary64.

use alloc::vec::Vec;

use crate::error::Error;
use crate::float::{ceil_i64, floor_i64, sqrt};
use crate::limits::{
    MAX_CONTROL_POINT_SUBPIXELS, MAX_PREPARED_COORDINATE, MAX_SEGMENTS_PER_FILL,
    SUBPIXELS_PER_PIXEL,
};
use crate::path::{Fill, PathCommand, Point, Transform, validate_path};
use crate::prepared::{PreparedFill, Segment};

/// Prepares a fill (section 3): turns its path into the directed integer
/// line segments that rasterization consumes, with the fill's rule.
///
/// - R9: the path's command sequence must be well formed, as
///   [`crate::validate_path`] checks; otherwise [`Error::PathGrammar`].
/// - R17: the transform's entries must be finite, else
///   [`Error::NonFiniteTransform`]; every transformed control point must
///   be finite with |32·x|, |32·y| ≤ 2^20, else
///   [`Error::ControlPointOutOfRange`] naming its command.
/// - R18: every point of the path is transformed, each sum and product
///   in f64 in the order the rule writes them.
/// - R19: quadratic and cubic curves are flattened after transforming,
///   with the segment count of Wang's formula at tolerance 1/16 pixel,
///   evaluated as the rule writes it.
/// - R20: every vertex is rounded exactly to the subpixel grid (ties
///   toward +∞) and must satisfy |X|, |Y| ≤ 2^20, else
///   [`Error::PreparedVertexOutOfRange`]; each subpath becomes a closed
///   polygon, closing segment included, with zero-length segments
///   dropped.
/// - R21: the result holds the segments of all subpaths, in no meaningful
///   order, at most 2^20 of them, else [`Error::TooManySegments`].
/// - R22: an empty path, a single-vertex subpath, and a subpath whose
///   vertices round to one point give no segments; a singular transform
///   is allowed.
///
/// The checks run in that order: grammar, then the transform, then every
/// transformed point in command order (so the error names the first
/// offending command), and only then flattening and rounding.
///
/// It uses only correctly rounded IEEE 754 binary64 arithmetic with no
/// fused multiply-add, so it gives identical results on every platform.
pub fn prepare(fill: &Fill) -> Result<PreparedFill, Error> {
    // R9.
    validate_path(&fill.path)?;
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

    let mut segments = Vec::new();
    let mut subpath = Subpath::default();
    // The current point, as a transformed f64 point (R19's P_0).
    let mut current = (0.0, 0.0);
    for cmd in commands {
        match cmd {
            Cmd::Move(p) => {
                subpath.finish(&mut segments);
                subpath.vertex(p)?;
                current = p;
            }
            Cmd::Line(p) => {
                subpath.vertex(p)?;
                current = p;
            }
            Cmd::Quad(c, p) => {
                flatten_quad(current, c, p, |v| subpath.vertex(v))?;
                current = p;
            }
            Cmd::Cubic(c1, c2, p) => {
                flatten_cubic(current, c1, c2, p, |v| subpath.vertex(v))?;
                current = p;
            }
            // R9 allows only `MoveTo` after `Close`, which finishes the
            // subpath; finishing it here as well changes nothing.
            Cmd::Close => subpath.finish(&mut segments),
        }
    }
    subpath.finish(&mut segments);

    // R21.
    if segments.len() > MAX_SEGMENTS_PER_FILL {
        return Err(Error::TooManySegments {
            count: segments.len(),
        });
    }
    Ok(PreparedFill {
        segments,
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
    let m = sqrt((ux * ux) + (uy * uy));
    wang_count(sqrt(m * 4.0))
}

/// R19: the segment count for a cubic, n = max(1, ceil(sqrt(m·12))) with
/// m the larger of the lengths of u and v.
fn cubic_count(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64)) -> usize {
    let ux = (p0.0 - (2.0 * p1.0)) + p2.0;
    let uy = (p0.1 - (2.0 * p1.1)) + p2.1;
    let vx = (p1.0 - (2.0 * p2.0)) + p3.0;
    let vy = (p1.1 - (2.0 * p2.1)) + p3.1;
    let mu = sqrt((ux * ux) + (uy * uy));
    let mv = sqrt((vx * vx) + (vy * vy));
    // R19: max of two non-negative finite values; which one is taken when
    // they are equal does not matter.
    let m = if mu >= mv { mu } else { mv };
    wang_count(sqrt(m * 12.0))
}

/// R19: max(1, ceil(r)). Within R17's limits r < 1492, so the count is
/// small.
fn wang_count(r: f64) -> usize {
    ceil_i64(r).max(1) as usize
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
/// `v` is finite with |32·v| ≤ 2^20 plus rounding error (R17 bounds every
/// control point, and a flattened point is a convex combination of them),
/// so s is far inside the range where `floor_i64` is exact.
fn round_subpixel(v: f64) -> i64 {
    // R20: s = v·32, exact in f64 (a power-of-two scaling).
    let s = v * f64::from(SUBPIXELS_PER_PIXEL);
    let r = floor_i64(s);
    // R20: f = s − r is exact, since r and s are within a unit of each
    // other and s is small.
    let f = s - (r as f64);
    if f >= 0.5 { r + 1 } else { r }
}

/// The rounded vertices of the subpath being built (R20).
#[derive(Default)]
struct Subpath {
    vertices: Vec<(i32, i32)>,
}

impl Subpath {
    /// R20: rounds a point of the subpath to the subpixel grid and checks
    /// it against |X|, |Y| ≤ 2^20.
    fn vertex(&mut self, (x, y): (f64, f64)) -> Result<(), Error> {
        let (rx, ry) = (round_subpixel(x), round_subpixel(y));
        let limit = i64::from(MAX_PREPARED_COORDINATE);
        if rx.abs() > limit || ry.abs() > limit {
            return Err(Error::PreparedVertexOutOfRange { x: rx, y: ry });
        }
        // In range, so the conversions are exact.
        self.vertices.push((rx as i32, ry as i32));
        Ok(())
    }

    /// R20: appends the closed polygon v_0 → ... → v_{k−1} → v_0, dropping
    /// segments whose end points are equal, and empties the subpath. R22:
    /// no vertices, one vertex, or vertices all equal give no segments.
    fn finish(&mut self, out: &mut Vec<Segment>) {
        let k = self.vertices.len();
        for i in 0..k {
            let (x0, y0) = self.vertices[i];
            let (x1, y1) = self.vertices[(i + 1) % k];
            if (x0, y0) != (x1, y1) {
                out.push(Segment::new(x0, y0, x1, y1));
            }
        }
        self.vertices.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::PathGrammarError;
    use crate::path::{FillRule, Path};
    use alloc::vec;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn fill(path: Path, transform: Transform) -> Fill {
        Fill {
            path,
            rule: FillRule::NonZero,
            transform,
        }
    }

    fn segs(fill: &Fill) -> Vec<(i32, i32, i32, i32)> {
        prepare(fill)
            .expect("prepares")
            .segments
            .iter()
            .map(|s| (s.x0, s.y0, s.x1, s.y1))
            .collect()
    }

    fn line_fill(points: &[(f64, f64)], transform: Transform) -> Fill {
        let mut path = Path::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        fill(path, transform)
    }

    #[test]
    fn r9_grammar_errors_are_reported() {
        let mut path = Path::new();
        path.line_to(1.0, 1.0);
        assert_eq!(
            prepare(&fill(path, Transform::IDENTITY)),
            Err(Error::PathGrammar {
                command: 0,
                error: PathGrammarError::DrawingWithoutMoveTo
            })
        );
        let mut path = Path::new();
        path.move_to(0.0, 0.0).close().line_to(1.0, 0.0);
        assert_eq!(
            prepare(&fill(path, Transform::IDENTITY)),
            Err(Error::PathGrammar {
                command: 2,
                error: PathGrammarError::CommandAfterClose
            })
        );
    }

    #[test]
    fn r17_transform_must_be_finite() {
        let tri = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)];
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for entry in 0..4 {
                let mut e = [1.0, 0.0, 0.0, 1.0];
                e[entry] = bad;
                let t = Transform::new(e[0], e[1], e[2], e[3]);
                assert_eq!(prepare(&line_fill(&tri, t)), Err(Error::NonFiniteTransform));
            }
        }
        // Even an empty path checks the transform.
        let t = Transform::new(f64::NAN, 0.0, 0.0, 1.0);
        assert_eq!(
            prepare(&fill(Path::new(), t)),
            Err(Error::NonFiniteTransform)
        );
    }

    #[test]
    fn r17_control_point_limits() {
        // Exactly 2^15 px (2^20 subpixels) is allowed, in both signs.
        let edge = 32768.0;
        assert_eq!(
            segs(&line_fill(
                &[(-edge, -edge), (edge, -edge), (edge, edge)],
                Transform::IDENTITY
            )),
            vec![
                (-1048576, -1048576, 1048576, -1048576),
                (1048576, -1048576, 1048576, 1048576),
                (1048576, 1048576, -1048576, -1048576),
            ]
        );
        // The next f64 past it is not, and the error names the command.
        let past = f64::from_bits(edge.to_bits() + 1);
        assert_eq!(
            prepare(&line_fill(
                &[(0.0, 0.0), (1.0, 0.0), (0.0, -past)],
                Transform::IDENTITY
            )),
            Err(Error::ControlPointOutOfRange { command: 2 })
        );
        // The check is on the transformed point: 20000 scaled by 2 is past.
        assert_eq!(
            prepare(&line_fill(
                &[(20000.0, 0.0), (0.0, 1.0)],
                Transform::scale(2.0)
            )),
            Err(Error::ControlPointOutOfRange { command: 0 })
        );
        // 32·x overflowing to infinity, and an infinite or NaN point.
        for bad in [(1e308, 0.0), (0.0, f64::INFINITY), (f64::NAN, 0.0)] {
            assert_eq!(
                prepare(&line_fill(&[(0.0, 0.0), bad], Transform::IDENTITY)),
                Err(Error::ControlPointOutOfRange { command: 1 })
            );
        }
        // 0·∞ in the transform is NaN.
        assert_eq!(
            prepare(&line_fill(
                &[(f64::INFINITY, 0.0)],
                Transform::new(0.0, 0.0, 0.0, 1.0)
            )),
            Err(Error::ControlPointOutOfRange { command: 0 })
        );
        // A curve's control points are checked, not only its end point.
        let mut path = Path::new();
        path.move_to(0.0, 0.0).quad_to(p(40000.0, 0.0), p(0.0, 1.0));
        assert_eq!(
            prepare(&fill(path, Transform::IDENTITY)),
            Err(Error::ControlPointOutOfRange { command: 1 })
        );
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .cubic_to(p(1.0, 1.0), p(2.0, f64::NAN), p(3.0, 0.0));
        assert_eq!(
            prepare(&fill(path, Transform::IDENTITY)),
            Err(Error::ControlPointOutOfRange { command: 1 })
        );
        // The first offending command is named.
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .line_to(1e9, 0.0)
            .line_to(f64::NAN, 0.0);
        assert_eq!(
            prepare(&fill(path, Transform::IDENTITY)),
            Err(Error::ControlPointOutOfRange { command: 1 })
        );
    }

    #[test]
    fn r18_transform_example() {
        // R18: M = [[2, 0], [0, 1]], (1.5, 2) becomes (3, 2).
        let m = Transform::new(2.0, 0.0, 0.0, 1.0);
        assert_eq!(transform(m, p(1.5, 2.0)), (3.0, 2.0));
        assert_eq!(
            segs(&line_fill(&[(0.0, 0.0), (1.5, 2.0), (0.0, 2.0)], m)),
            vec![(0, 0, 96, 64), (96, 64, 0, 64), (0, 64, 0, 0)]
        );
        // The off-diagonal entries: x' = m01·y, y' = m10·x.
        let swap = Transform::new(0.0, 1.0, 1.0, 0.0);
        assert_eq!(transform(swap, p(1.0, 2.0)), (2.0, 1.0));
        // The two products are each rounded before the sum.
        let m = Transform::new(0.1, 0.2, 0.0, 1.0);
        let (x, _) = transform(m, p(3.0, 3.0));
        assert_eq!(x.to_bits(), ((0.1 * 3.0) + (0.2 * 3.0_f64)).to_bits());
    }

    #[test]
    fn r19_quadratic_example() {
        // R19: (0, 0), (2, 4), (4, 0): u = (0, −8), m = 8, n = 6.
        assert_eq!(quad_count((0.0, 0.0), (2.0, 4.0), (4.0, 0.0)), 6);
        let mut pts = Vec::new();
        flatten_quad((0.0, 0.0), (2.0, 4.0), (4.0, 0.0), |q| {
            pts.push(q);
            Ok(())
        })
        .unwrap();
        let expect = [
            (0.6667, 1.1111),
            (1.3333, 1.7778),
            (2.0, 2.0),
            (2.6667, 1.7778),
            (3.3333, 1.1111),
            (4.0, 0.0),
        ];
        assert_eq!(pts.len(), expect.len());
        for (got, want) in pts.iter().zip(expect) {
            assert!(
                (got.0 - want.0).abs() < 5e-5 && (got.1 - want.1).abs() < 5e-5,
                "{got:?} vs {want:?}"
            );
        }
        // The end point is passed through, not evaluated.
        assert_eq!(pts[5], (4.0, 0.0));
        // Through prepare: 6 vertices after the MoveTo, rounded.
        let mut path = Path::new();
        path.move_to(0.0, 0.0).quad_to(p(2.0, 4.0), p(4.0, 0.0));
        let got = segs(&fill(path, Transform::IDENTITY));
        assert_eq!(
            got,
            vec![
                (0, 0, 21, 36),
                (21, 36, 43, 57),
                (43, 57, 64, 64),
                (64, 64, 85, 57),
                (85, 57, 107, 36),
                (107, 36, 128, 0),
                (128, 0, 0, 0),
            ]
        );
    }

    #[test]
    fn r19_cubic_example() {
        // R19: (0, 0), (0, 2), (6, 2), (6, 0): m = sqrt(40), n = 9.
        assert_eq!(
            cubic_count((0.0, 0.0), (0.0, 2.0), (6.0, 2.0), (6.0, 0.0)),
            9
        );
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .cubic_to(p(0.0, 2.0), p(6.0, 2.0), p(6.0, 0.0));
        let got = segs(&fill(path, Transform::IDENTITY));
        assert_eq!(got.len(), 10);
        assert_eq!((got[0].0, got[0].1), (0, 0));
        assert_eq!((got[8].2, got[8].3), (192, 0));
        assert_eq!(got[9], (192, 0, 0, 0));
        // Symmetric about x = 3, so the midpoint t = 1/2 is not a vertex
        // (n is odd) and the curve's peak 1.5 px lies between vertices.
        assert!(got.iter().all(|s| s.1 <= 48 && s.3 <= 48));
    }

    #[test]
    fn r19_counts() {
        // A straight "curve" has u = v = 0, so n = max(1, 0) = 1: one
        // segment to the end point.
        assert_eq!(quad_count((0.0, 0.0), (1.0, 0.0), (2.0, 0.0)), 1);
        assert_eq!(
            cubic_count((0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)),
            1
        );
        // m·4 = 4 exactly gives n = 2, not 3 (ceil of an integer).
        assert_eq!(quad_count((0.0, 0.0), (0.0, -0.5), (0.0, 0.0)), 2);
        // The cubic takes the larger of |u| and |v|: here |v| = 3 and
        // m·12 = 36, so n = 6.
        assert_eq!(
            cubic_count((0.0, 0.0), (0.0, 0.0), (0.0, 0.0), (0.0, 3.0)),
            6
        );
        // The largest count R19 allows, at R17's corners.
        let e = 32768.0;
        let n = cubic_count((-e, -e), (e, e), (-e, -e), (e, e));
        assert!(n <= 1492, "{n}");
    }

    #[test]
    fn r19_cubic_weights() {
        // At t = 1/2 every weight is exact: a = d = 1/8, b = c = 3/8.
        let mut pts = Vec::new();
        // |u| = |v| = 0.1414, so n = 2 and the one inner vertex has t = 1/2.
        let (p0, p1, p2, p3) = ((0.0, 0.0), (0.0, 0.1), (0.1, 0.1), (0.1, 0.0));
        assert_eq!(cubic_count(p0, p1, p2, p3), 2);
        flatten_cubic(p0, p1, p2, p3, |q| {
            pts.push(q);
            Ok(())
        })
        .unwrap();
        let (a, b, c, d) = (0.125, 0.375, 0.375, 0.125);
        let x = (((a * p0.0) + (b * p1.0)) + (c * p2.0)) + (d * p3.0);
        let y = (((a * p0.1) + (b * p1.1)) + (c * p2.1)) + (d * p3.1);
        assert_eq!(pts, vec![(x, y), p3]);
    }

    #[test]
    fn r20_rounding() {
        // R20's examples.
        assert_eq!(round_subpixel(4.6), 147);
        assert_eq!(round_subpixel(0.015625), 1);
        assert_eq!(round_subpixel(-0.015625), 0);
        // Ties go toward +∞ on both sides of zero.
        assert_eq!(round_subpixel(1.5 / 32.0), 2);
        assert_eq!(round_subpixel(-1.5 / 32.0), -1);
        assert_eq!(round_subpixel(-2.5 / 32.0), -2);
        assert_eq!(round_subpixel(0.0), 0);
        assert_eq!(round_subpixel(-0.0), 0);
        // The largest f64 below 1/2 subpixel rounds down; floor(s + 0.5)
        // would give 1 here, which is why R20 forbids it.
        let below_half = f64::from_bits(0.5f64.to_bits() - 1);
        assert_eq!(round_subpixel(below_half / 32.0), 0);
        assert_eq!(round_subpixel(-below_half / 32.0), 0);
        // 1.8 px is 57.6 subpixels.
        assert_eq!(round_subpixel(1.8), 58);
        assert_eq!(round_subpixel(-1.8), -58);
        assert_eq!(round_subpixel(32768.0), 1 << 20);
        assert_eq!(round_subpixel(-32768.0), -(1 << 20));
    }

    #[test]
    fn r20_vertex_limit() {
        let mut sp = Subpath::default();
        assert_eq!(sp.vertex((32768.0, -32768.0)), Ok(()));
        // Past R17's bound, only to show R20's own check.
        let x = 32768.0 + 1.0 / 32.0;
        assert_eq!(
            sp.vertex((x, 0.0)),
            Err(Error::PreparedVertexOutOfRange {
                x: (1 << 20) + 1,
                y: 0
            })
        );
        assert_eq!(
            sp.vertex((0.0, -x)),
            Err(Error::PreparedVertexOutOfRange {
                x: 0,
                y: -(1 << 20) - 1
            })
        );
    }

    #[test]
    fn r20_closed_polygon_and_dropped_segments() {
        // An open subpath gets its closing segment.
        assert_eq!(
            segs(&line_fill(
                &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)],
                Transform::IDENTITY
            )),
            vec![(0, 0, 32, 0), (32, 0, 32, 32), (32, 32, 0, 0)]
        );
        // Repeated points, points that round together, and a last vertex
        // equal to the first give no zero-length segments.
        let pts = [
            (0.0, 0.0),
            (0.0, 0.0),
            (1.0, 0.0),
            (1.001, 0.0),
            (1.0, 1.0),
            (0.0, 0.0),
        ];
        assert_eq!(
            segs(&line_fill(&pts, Transform::IDENTITY)),
            vec![(0, 0, 32, 0), (32, 0, 32, 32), (32, 32, 0, 0)]
        );
        // `Close` adds nothing beyond the implicit closing segment.
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .line_to(1.0, 0.0)
            .line_to(1.0, 1.0)
            .close();
        assert_eq!(
            segs(&fill(path, Transform::IDENTITY)),
            vec![(0, 0, 32, 0), (32, 0, 32, 32), (32, 32, 0, 0)]
        );
        // A two-vertex subpath goes there and back.
        assert_eq!(
            segs(&line_fill(&[(0.0, 0.0), (1.0, 1.0)], Transform::IDENTITY)),
            vec![(0, 0, 32, 32), (32, 32, 0, 0)]
        );
    }

    #[test]
    fn r21_all_subpaths_and_the_rule() {
        // Section 9.3: two subpaths, both closed.
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .line_to(2.0, 0.0)
            .line_to(2.0, 1.0)
            .line_to(0.0, 1.0)
            .close()
            .move_to(1.5, 0.0)
            .line_to(3.5, 0.0)
            .line_to(3.5, 1.0)
            .line_to(1.5, 1.0)
            .close();
        let f = Fill {
            path,
            rule: FillRule::EvenOdd,
            transform: Transform::IDENTITY,
        };
        let got = prepare(&f).unwrap();
        assert_eq!(got.rule, FillRule::EvenOdd);
        let s: Vec<_> = got
            .segments
            .iter()
            .map(|s| (s.x0, s.y0, s.x1, s.y1))
            .collect();
        assert_eq!(
            s,
            vec![
                (0, 0, 64, 0),
                (64, 0, 64, 32),
                (64, 32, 0, 32),
                (0, 32, 0, 0),
                (48, 0, 112, 0),
                (112, 0, 112, 32),
                (112, 32, 48, 32),
                (48, 32, 48, 0),
            ]
        );
        // A MoveTo without Close also ends the previous subpath, which is
        // closed implicitly.
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .line_to(1.0, 0.0)
            .line_to(1.0, 1.0)
            .move_to(2.0, 0.0)
            .line_to(3.0, 1.0);
        assert_eq!(
            segs(&fill(path, Transform::IDENTITY)),
            vec![
                (0, 0, 32, 0),
                (32, 0, 32, 32),
                (32, 32, 0, 0),
                (64, 0, 96, 32),
                (96, 32, 64, 0),
            ]
        );
    }

    #[test]
    fn r21_segment_limit() {
        // A zigzag of n distinct vertices gives n segments.
        let zigzag = |n: usize| {
            let mut path = Path::new();
            for k in 0..n {
                let (x, y) = ((k % 2000) as f64 / 32.0, (k / 2000) as f64 / 32.0);
                if k == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            fill(path, Transform::IDENTITY)
        };
        let ok = prepare(&zigzag(MAX_SEGMENTS_PER_FILL)).unwrap();
        assert_eq!(ok.segments.len(), MAX_SEGMENTS_PER_FILL);
        assert_eq!(
            prepare(&zigzag(MAX_SEGMENTS_PER_FILL + 1)),
            Err(Error::TooManySegments {
                count: MAX_SEGMENTS_PER_FILL + 1
            })
        );
    }

    #[test]
    fn r22_degenerate_input() {
        assert_eq!(segs(&fill(Path::new(), Transform::IDENTITY)), vec![]);
        // A lone MoveTo, and a lone MoveTo closed.
        assert_eq!(segs(&line_fill(&[(1.0, 1.0)], Transform::IDENTITY)), vec![]);
        let mut path = Path::new();
        path.move_to(1.0, 1.0).close().move_to(2.0, 2.0);
        assert_eq!(segs(&fill(path, Transform::IDENTITY)), vec![]);
        // Vertices that all round to one point.
        assert_eq!(
            segs(&line_fill(
                &[(0.0, 0.0), (0.01, 0.0), (0.0, 0.01)],
                Transform::IDENTITY
            )),
            vec![]
        );
        // A curve that rounds to one point.
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .cubic_to(p(0.01, 0.01), p(-0.01, 0.01), p(0.0, 0.0));
        assert_eq!(segs(&fill(path, Transform::IDENTITY)), vec![]);
        // A singular transform is allowed: everything maps to the origin,
        // or onto a line.
        let tri = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)];
        assert_eq!(
            segs(&line_fill(&tri, Transform::new(0.0, 0.0, 0.0, 0.0))),
            vec![]
        );
        assert_eq!(
            segs(&line_fill(&tri, Transform::new(1.0, 1.0, 0.0, 0.0))),
            vec![(0, 0, 32, 0), (32, 0, 0, 0)]
        );
    }

    #[test]
    fn worked_examples_9_1_and_9_2() {
        let rect = [(1.0, 1.0), (3.0, 1.0), (3.0, 2.0), (1.0, 2.0)];
        assert_eq!(
            segs(&line_fill(&rect, Transform::IDENTITY)),
            vec![
                (32, 32, 96, 32),
                (96, 32, 96, 64),
                (96, 64, 32, 64),
                (32, 64, 32, 32),
            ]
        );
        let tri = [(0.5, 0.25), (4.6, 1.8), (0.5, 1.8)];
        assert_eq!(
            segs(&line_fill(&tri, Transform::IDENTITY)),
            vec![(16, 8, 147, 58), (147, 58, 16, 58), (16, 58, 16, 8)]
        );
    }
}
