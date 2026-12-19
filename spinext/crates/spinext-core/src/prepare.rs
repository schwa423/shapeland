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
use core::mem;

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
///   Preparation stops as soon as the fill is certain to exceed the
///   limit, so the error's count is where it stopped, 2^20 + 1, a lower
///   bound on the fill's segment count.
/// - R22: an empty path, a single-vertex subpath, and a subpath whose
///   vertices round to one point give no segments; a singular transform
///   is allowed.
///
/// The checks run in that order: grammar, then the transform, then every
/// transformed point in command order (so the error names the first
/// offending command), and only then flattening and rounding, with
/// R20's range check on each vertex and R21's count as it grows.
///
/// It uses only correctly rounded IEEE 754 binary64 arithmetic with no
/// fused multiply-add, so it gives identical results on every platform.
pub fn prepare(fill: &Fill) -> Result<PreparedFill, Error> {
    Preparer::new().prepare(fill)
}

/// Scratch for preparing fills, reused across calls.
///
/// [`Preparer::prepare`] gives exactly what the one-shot [`prepare()`]
/// gives for the same fill, output and errors alike: the scratch holds
/// nothing that affects the output, since every buffer is cleared at the
/// start of each fill. A caller that prepares many fills, frame after
/// frame, holds one `Preparer` and so allocates its working memory once.
///
/// `Preparer` is `Send` and holds no shared state: use one per thread.
/// Its scratch grows to the largest fill prepared, and whether to drop it
/// is the owner's choice ([`Preparer::release_scratch`]).
#[derive(Debug, Default)]
pub struct Preparer {
    /// Pass 1's output: the fill's commands, transformed and checked.
    commands: Vec<Cmd>,
    /// Pass 2's output: R19's n for each curve, in command order. n ≤ 1492
    /// within R17's limits, so it fits.
    counts: Vec<u16>,
    /// The rounded vertices of the subpath being built, lent to the
    /// [`Builder`] during pass 3 and taken back after it.
    vertices: Vec<(i32, i32)>,
}

impl Preparer {
    /// A `Preparer` with no scratch; it allocates nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Prepares a fill (section 3), as [`prepare()`] does, reusing this
    /// `Preparer`'s scratch.
    ///
    /// Three passes over the commands: pass 1 checks the grammar and the
    /// transform and transforms and checks every point; pass 2 computes
    /// each curve's count and from them a bound on the segments, from
    /// which the output is reserved; pass 3 flattens, rounds and builds
    /// the segments. Only pass 1 and pass 3 can fail, in the order the
    /// one-shot function's documentation gives.
    pub fn prepare(&mut self, fill: &Fill) -> Result<PreparedFill, Error> {
        self.commands.clear();
        self.counts.clear();
        self.vertices.clear();
        self.transform_commands(fill)?;
        let bound = self.count_segments();
        let mut builder = Builder {
            segments: Vec::with_capacity(reserve(bound)),
            vertices: mem::take(&mut self.vertices),
        };
        let built = build(&self.commands, &self.counts, &mut builder);
        // Taken back on error too, so the scratch keeps its capacity.
        self.vertices = builder.vertices;
        built?;
        let mut segments = builder.segments;
        // Q3: shrunk when the bound was far off. At most half the
        // capacity used gives a capacity under twice the length after.
        if segments.len() * 2 <= segments.capacity() {
            segments.shrink_to_fit();
        }
        Ok(PreparedFill {
            segments,
            rule: fill.rule,
        })
    }

    /// Frees the scratch; the next fill allocates it again.
    pub fn release_scratch(&mut self) {
        *self = Self::new();
    }

    /// Pass 1. R9, R17's transform check, then R18: transform every
    /// point, and R17: check each one, before any flattening.
    fn transform_commands(&mut self, fill: &Fill) -> Result<(), Error> {
        // R9.
        validate_path(&fill.path)?;
        let m = fill.transform;
        // R17: the four entries must be finite.
        if ![m.m00, m.m01, m.m10, m.m11].iter().all(|v| v.is_finite()) {
            return Err(Error::NonFiniteTransform);
        }

        // R18: transform every point, and R17: check each one, before any
        // flattening.
        self.commands.reserve(fill.path.commands.len());
        for (index, cmd) in fill.path.commands.iter().enumerate() {
            let t = |p: Point| -> Result<(f64, f64), Error> {
                let q = transform(m, p);
                if in_range(q) {
                    Ok(q)
                } else {
                    Err(Error::ControlPointOutOfRange { command: index })
                }
            };
            self.commands.push(match *cmd {
                PathCommand::MoveTo(p) => Cmd::Move(t(p)?),
                PathCommand::LineTo(p) => Cmd::Line(t(p)?),
                PathCommand::QuadTo(c, p) => Cmd::Quad(t(c)?, t(p)?),
                PathCommand::CubicTo(c1, c2, p) => Cmd::Cubic(t(c1)?, t(c2)?, t(p)?),
                PathCommand::Close => Cmd::Close,
            });
        }
        Ok(())
    }

    /// Pass 2. R19's n for each curve into the count scratch, and the
    /// bound B on the fill's segment count: 1 for a move or a line, n
    /// for a curve, 0 for a close.
    ///
    /// A subpath stores at most 1 + its lines + Σ n vertices and gives at
    /// most one segment per stored vertex, closing segment included
    /// (R20), so B bounds the segments. Nothing here can fail: pass 1
    /// checked every point.
    fn count_segments(&mut self) -> usize {
        let mut bound = 0usize;
        // The current point, as a transformed f64 point (R19's P_0).
        let mut current = (0.0, 0.0);
        for cmd in &self.commands {
            match *cmd {
                Cmd::Move(p) | Cmd::Line(p) => {
                    bound += 1;
                    current = p;
                }
                Cmd::Quad(c, p) => {
                    let n = quad_count(current, c, p);
                    self.counts.push(count_u16(n));
                    bound += n;
                    current = p;
                }
                Cmd::Cubic(c1, c2, p) => {
                    let n = cubic_count(current, c1, c2, p);
                    self.counts.push(count_u16(n));
                    bound += n;
                    current = p;
                }
                Cmd::Close => {}
            }
        }
        bound
    }
}

/// R19's n as stored in the count scratch. Within R17's limits n ≤ 1492.
fn count_u16(n: usize) -> u16 {
    debug_assert!(n <= usize::from(u16::MAX), "{n}");
    n as u16
}

/// The capacity reserved for the output of a fill whose segment bound is
/// `bound`: the bound, capped at R21's 2^20 + 1, the most segments the
/// [`Builder`] holds before it returns [`Error::TooManySegments`].
fn reserve(bound: usize) -> usize {
    bound.min(MAX_SEGMENTS_PER_FILL + 1)
}

/// Pass 3. Flattens each curve with the count pass 2 computed for it
/// (R19), and rounds and builds every vertex (R20, R21) in command
/// order.
fn build(commands: &[Cmd], counts: &[u16], builder: &mut Builder) -> Result<(), Error> {
    // The current point, as a transformed f64 point (R19's P_0).
    let mut current = (0.0, 0.0);
    // The index in `counts` of the next curve's count.
    let mut curve = 0;
    for cmd in commands {
        match *cmd {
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
                let n = usize::from(counts[curve]);
                curve += 1;
                flatten_quad_n(current, c, p, n, |v| builder.vertex(v))?;
                current = p;
            }
            Cmd::Cubic(c1, c2, p) => {
                let n = usize::from(counts[curve]);
                curve += 1;
                flatten_cubic_n(current, c1, c2, p, n, |v| builder.vertex(v))?;
                current = p;
            }
            // R9 allows only `MoveTo` after `Close`, which finishes the
            // subpath; finishing it here as well changes nothing.
            Cmd::Close => builder.finish()?,
        }
    }
    builder.finish()
}

/// A path command with its points transformed (R18) and checked (R17).
#[derive(Clone, Copy, Debug)]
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
#[cfg(test)]
fn flatten_quad(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    emit: impl FnMut((f64, f64)) -> Result<(), Error>,
) -> Result<(), Error> {
    flatten_quad_n(p0, p1, p2, quad_count(p0, p1, p2), emit)
}

/// R19: flattens a quadratic from `p0` (the current point) into `n`
/// segments, passing P_1 ... P_n to `emit`; P_n is the end point itself,
/// not evaluated. The first preparation passes R19's n
/// (`quad_count(p0, p1, p2)` on transformed points), the second R19b F2's
/// n on untransformed points (`crate::flat`).
pub(crate) fn flatten_quad_n(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    n: usize,
    mut emit: impl FnMut((f64, f64)) -> Result<(), Error>,
) -> Result<(), Error> {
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
#[cfg(test)]
fn flatten_cubic(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    emit: impl FnMut((f64, f64)) -> Result<(), Error>,
) -> Result<(), Error> {
    flatten_cubic_n(p0, p1, p2, p3, cubic_count(p0, p1, p2, p3), emit)
}

/// R19: flattens a cubic from `p0` (the current point) into `n`
/// segments, passing P_1 ... P_n to `emit`; P_n is the end point itself,
/// not evaluated. The first preparation passes R19's n
/// (`cubic_count(p0, p1, p2, p3)` on transformed points), the second
/// R19b F2's n on untransformed points (`crate::flat`).
pub(crate) fn flatten_cubic_n(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    n: usize,
    mut emit: impl FnMut((f64, f64)) -> Result<(), Error>,
) -> Result<(), Error> {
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
    // R20: f = s − r. It is exact except for s in (−1/2, 0): elsewhere
    // r = 0, or s and r are within a factor of two of each other
    // (Sterbenz). For s in (−1/2, 0), r = −1 and s + 1 may need more bits
    // than f64 holds, so f is rounded; but its true value exceeds 1/2,
    // and 0.5 is representable, so the rounded f is still ≥ 0.5 and the
    // comparison below is decided as with the exact f.
    let f = s - (r as f64);
    if f >= 0.5 { r + 1 } else { r }
}

/// The segments of the finished subpaths (R21) and the rounded vertices
/// of the subpath being built (R20).
///
/// R21 is checked as the fill is built, not only at the end, so that a
/// fill over the limit fails in memory bounded by the limit rather than
/// after storing all of its segments. Consecutive equal vertices are
/// stored once: the segment between them has zero length and R20 drops
/// it, so the segments are the same. Then each stored vertex after the
/// first adds a segment of nonzero length, and the subpath being built
/// will give at least `vertices.len() − 1` segments.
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
        // exceeds the limit at exactly limit + 1. This can report R21
        // before a later vertex's R20 range error, but that error cannot
        // occur once R17 has passed: a flattened point is a convex
        // combination of checked control points.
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
    ///
    /// The pairs are (0, 1) ... (k − 2, k − 1), then the closing pair
    /// (k − 1, 0).
    fn finish(&mut self) -> Result<(), Error> {
        for pair in self.vertices.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            if (x0, y0) != (x1, y1) {
                self.segments.push(Segment::new(x0, y0, x1, y1));
            }
        }
        if let (Some(&(x0, y0)), Some(&(x1, y1))) = (self.vertices.last(), self.vertices.first())
            && (x0, y0) != (x1, y1)
        {
            self.segments.push(Segment::new(x0, y0, x1, y1));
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

    /// Flattens a quadratic (three points) or a cubic (four) and returns
    /// the bits of P_1 ... P_{n−1}, the evaluated points before rounding.
    fn flattened_bits(pts: &[(f64, f64)]) -> Vec<(u64, u64)> {
        let mut out = Vec::new();
        let emit = |q: (f64, f64)| {
            out.push((q.0.to_bits(), q.1.to_bits()));
            Ok(())
        };
        match *pts {
            [p0, p1, p2] => flatten_quad(p0, p1, p2, emit).unwrap(),
            [p0, p1, p2, p3] => flatten_cubic(p0, p1, p2, p3, emit).unwrap(),
            _ => unreachable!(),
        }
        let end = out.pop().expect("P_n is always passed");
        assert_eq!(
            end,
            (
                pts[pts.len() - 1].0.to_bits(),
                pts[pts.len() - 1].1.to_bits()
            )
        );
        out
    }

    #[test]
    fn r19_evaluation_order_bit_for_bit() {
        // Irregular control points with n = 11, 11, 18 and 20, so t is not
        // dyadic and every weight and sum is rounded. The expected bits
        // were computed in Python (whose floats are IEEE binary64), not by
        // this file: R19's n, t = i/n, mt = 1 − t, the weights and the
        // sums, each with the parenthesization the rule writes, e.g. for
        // the quadratic `((a*x0) + (b*x1)) + (c*x2)` with `a = mt*mt`,
        // `b = (2.0*mt)*t`, `c = t*t`. Re-associating a sum, or a weight
        // such as `((3·mt)·mt)·t` as `3·(mt·(mt·t))`, changes some of
        // these bits even where the rounded vertex would not move.
        let quad = [(0.1, 0.7), (13.37, -2.9), (5.123, 9.81)];
        assert_eq!(
            flattened_bits(&quad),
            [
                (0x4002ade07c07ebd3, 0x3fc7125d429a313b),
                (0x4010db49d0086525, 0xbfb1e61a92bec07c),
                (0x4016f3731c73b41a, 0xbfa9da98294c6b50),
                (0x401b9f6c2345e2c9, 0x3fce8792ffbf0170),
                (0x401edf34e47ef12f, 0x3fe981e77535bd26),
                (0x40205966b00f6fa8, 0x3ffa012f4e9e97d2),
                (0x40208d1acb12d695, 0x4005c8d28e0185f7),
                (0x40200ab6c349ad5e, 0x40105c9548b20eba),
                (0x401da4753167e808, 0x4016e8cfd8bb8931),
                (0x4019c74c96a3550e, 0x401e8918f71d325b),
            ]
        );
        let quad = [(-3.3, 1.1), (7.77, 12.5), (20.2, -4.4)];
        assert_eq!(
            flattened_bits(&quad),
            [
                (0xbff46aa1a3c1600a, 0x400782c01b14bbe1),
                (0x3fe8a739a1b96b96, 0x40113d5af9a723f7),
                (0x4006b6f74886ba58, 0x4014da572abcb87d),
                (0x4013b914e734372e, 0x40169854a0cb1b81),
                (0x401c2db2fd09bb72, 0x401677535bd24d02),
                (0x40225caaf2e1f4ff, 0x401477535bd24d04),
                (0x4026adfed0b16168, 0x40109854a0cb1b81),
                (0x402b0ad517f322f4, 0x4005b4ae557970f9),
                (0x402f732dc8a739a3, 0x3fe9ead7cd391fb0),
                (0x4031f3847166d2b8, 0xbff8fa7fc9d6883c),
            ]
        );
        let cubic = [(0.3, 0.2), (4.1, 11.7), (9.9, -3.3), (14.6, 5.55)];
        assert_eq!(
            flattened_bits(&cubic),
            [
                (0x3fee71374605c254, 0x3ffe143129c9eb9f),
                (0x3ffa2f0e65d68ff9, 0x4008f7a46a7938f5),
                (0x4002d18a6dfc3518, 0x400fcc536fe1a8c5),
                (0x4008c3cf660c8062, 0x4011f91dfd54c57f),
                (0x400ee7cdfe747256, 0x4012e9ba302e12ad),
                (0x40129b7f0d4629b8, 0x4012ed097b425ed1),
                (0x4015d56bced63615, 0x4012381709574cc5),
                (0x40191e693596827d, 0x4010ffee05327f68),
                (0x401c733333333334, 0x400ef33333333333),
                (0x401fd085b9586c72, 0x400bb449e2a47c74),
                (0x4021998e5cd9293b, 0x4008ad366e44204e),
                (0x40234bda12f684be, 0x4006480f2b9d6482),
                (0x4024fd83f7da5ae2, 0x4004eeea703b8eca),
                (0x4026acea045abdc6, 0x40050bde91a9e4e4),
                (0x4028586a314dbf88, 0x40070901e573ac92),
                (0x4029fe6277897245, 0x400b506ac1242b8b),
                (0x402b9d30cfe3e81f, 0x40112617bd2353c9),
            ]
        );
        let cubic = [(-7.1, 2.2), (3.3, -9.9), (12.12, 8.08), (1.01, 0.5)];
        assert_eq!(
            flattened_bits(&cubic),
            [
                (0xc0163771758e2194, 0x3fe3510f51ac9afc),
                (0xc0102ed916872b03, 0xbfe2a9e6eeb70261),
                (0xc004b56a161e4f74, 0xbff6702b40f66a55),
                (0xbff32474538ef34d, 0xbffe540cc78e9f6e),
                (0x3fbdf5c28f5c28fa, 0xc000d5c28f5c28f6),
                (0x3ff5683e425aee62, 0xc00090c0ad03d9a7),
                (0x40039ee978d4fdf2, 0xbffd60ee8d10f51c),
                (0x400b93dd97f62b69, 0xbff714b9cb6848be),
                (0x40113b65fd8adaba, 0xbfedcfa05143bf78),
                (0x401415c28f5c28f5, 0xbfd6147ae147ae18),
                (0x40164aecbfb15b57, 0x3fd1a1b5c7cd8985),
                (0x4017cccccccccccd, 0x3fec6bce8533b107),
                (0x40188d4af4f0d844, 0x3ff73861a60d4563),
                (0x40187e4f765fd8ac, 0x3ffec4ef88b97783),
                (0x401791c28f5c28f5, 0x40021851eb851eb8),
                (0x4015b98c7e28240b, 0x40036848beb5b2d5),
                (0x4012e795810624de, 0x4002fce5b4245f5b),
                (0x400e1b8bac710cb2, 0x400080b242070b8d),
                (0x40043c0b780346df, 0x3ff73c6fbd273d5f),
            ]
        );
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
        let mut sp = Builder::default();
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
        // One vertex more: the open segments alone pass the limit.
        assert_eq!(
            prepare(&zigzag(MAX_SEGMENTS_PER_FILL + 2)),
            Err(Error::TooManySegments {
                count: MAX_SEGMENTS_PER_FILL + 1
            })
        );
    }

    #[test]
    fn r21_stops_at_the_limit() {
        // 2^11 cubics, each spanning R17's range and flattening to about
        // 1492 segments, about 3·10^6 in all. Preparation stops at the
        // first count past the limit instead of storing them all.
        let e = 32768.0;
        let mut path = Path::new();
        path.move_to(-e, -e);
        for k in 0..2048 {
            let s = if k % 2 == 0 { 1.0 } else { -1.0 };
            path.cubic_to(p(s * e, s * e), p(-s * e, -s * e), p(s * e, s * e));
        }
        assert_eq!(
            prepare(&fill(path, Transform::IDENTITY)),
            Err(Error::TooManySegments {
                count: MAX_SEGMENTS_PER_FILL + 1
            })
        );
    }

    #[test]
    fn r21_counts_earlier_subpaths() {
        // Two subpaths of 600 000 distinct vertices each: neither alone
        // passes the limit, so preparation must stop inside the second
        // by counting the first's segments too.
        let mut path = Path::new();
        for sub in 0..2 {
            for k in 0..600_000usize {
                let x = (k % 2000) as f64 / 32.0;
                let y = (k / 2000) as f64 / 32.0 + 400.0 * sub as f64;
                if k == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
        }
        assert_eq!(
            prepare(&fill(path, Transform::IDENTITY)),
            Err(Error::TooManySegments {
                count: MAX_SEGMENTS_PER_FILL + 1
            })
        );
    }

    #[test]
    fn r21_repeated_vertices_do_not_count() {
        // Many copies of one vertex give one zero-length segment each,
        // which R20 drops, so they do not count toward R21.
        let mut b = Builder::default();
        for _ in 0..MAX_SEGMENTS_PER_FILL + 10 {
            assert_eq!(b.vertex((0.0, 0.0)), Ok(()));
        }
        assert_eq!(b.vertex((1.0, 0.0)), Ok(()));
        assert_eq!(b.finish(), Ok(()));
        let s: Vec<_> = b
            .segments
            .iter()
            .map(|s| (s.x0, s.y0, s.x1, s.y1))
            .collect();
        assert_eq!(s, vec![(0, 0, 32, 0), (32, 0, 0, 0)]);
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

#[cfg(test)]
mod preparer_tests {
    use super::*;
    use crate::path::{FillRule, Path};

    const fn assert_send<T: Send>() {}
    const _: () = assert_send::<Preparer>();

    /// One `Preparer`, reused across fills of lines, curves, two rules,
    /// an empty path, a released scratch and three errors, gives what
    /// the one-shot `prepare` gives for each.
    /// Mutation run: `Preparer::prepare` returning the fill's segments
    /// reversed: the first fill with more than one segment differed and
    /// the test failed; restored.
    #[test]
    fn preparer_equals_one_shot_prepare() {
        let mut tri = Path::new();
        tri.move_to(0.5, 0.25).line_to(4.6, 1.8).line_to(0.5, 1.8);
        let mut curves = Path::new();
        curves
            .move_to(1.0, 1.0)
            .quad_to(Point::new(10.0, 0.0), Point::new(20.0, 8.0))
            .cubic_to(
                Point::new(25.0, 30.0),
                Point::new(5.0, 40.0),
                Point::new(1.0, 12.0),
            )
            .close()
            .move_to(30.0, 30.0)
            .line_to(40.0, 31.0)
            .line_to(35.0, 45.0);
        let mut no_move = Path::new();
        no_move.line_to(1.0, 1.0);
        let mut far = Path::new();
        far.move_to(0.0, 0.0).line_to(1.0e6, 0.0).line_to(0.0, 1.0);
        let scaled = Transform::new(3.0, 0.5, -0.25, 2.0);
        let fills = [
            (tri.clone(), FillRule::NonZero, Transform::IDENTITY),
            (curves.clone(), FillRule::EvenOdd, scaled),
            (Path::new(), FillRule::NonZero, Transform::IDENTITY),
            (no_move, FillRule::NonZero, Transform::IDENTITY),
            (curves, FillRule::NonZero, Transform::IDENTITY),
            (far, FillRule::NonZero, Transform::IDENTITY),
            (
                tri.clone(),
                FillRule::NonZero,
                Transform::new(f64::NAN, 0.0, 0.0, 1.0),
            ),
            (tri, FillRule::EvenOdd, scaled),
        ];
        let mut preparer = Preparer::new();
        let mut errors = 0;
        let mut multi = 0;
        for (i, (path, rule, transform)) in fills.into_iter().enumerate() {
            let fill = Fill {
                path,
                rule,
                transform,
            };
            let want = prepare(&fill);
            match &want {
                Err(_) => errors += 1,
                Ok(f) if f.segments.len() > 1 => multi += 1,
                Ok(_) => {}
            }
            assert_eq!(preparer.prepare(&fill), want, "fill {i}");
            if i == 4 {
                preparer.release_scratch();
            }
        }
        assert_eq!(errors, 3, "the fills include three errors");
        assert!(
            multi >= 3,
            "the fills include several multi-segment outputs"
        );
        let mut d = Preparer::default();
        d.release_scratch();
    }

    fn path_fill(path: Path) -> Fill {
        Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        }
    }

    /// The R21 fill of `r21_stops_at_the_limit`: 2^11 cubics of about 1492
    /// segments each, failing midway through its one subpath with curve
    /// counts and vertices in the scratch.
    fn r21_cubics() -> Fill {
        let e = 32768.0;
        let mut path = Path::new();
        path.move_to(-e, -e);
        for k in 0..2048 {
            let s = if k % 2 == 0 { 1.0 } else { -1.0 };
            path.cubic_to(
                Point::new(s * e, s * e),
                Point::new(-s * e, -s * e),
                Point::new(s * e, s * e),
            );
        }
        path_fill(path)
    }

    /// Pass 2's counts and bound B, the reserve's cap at 2^20 + 1, and
    /// the shrink rule.
    /// Mutation runs: `reserve` returning the bound uncapped, and the
    /// shrink condition inverted; each failed this test; restored.
    #[test]
    fn bound_reserve_and_shrink() {
        let (q1, q2) = (Point::new(2.0, 4.0), Point::new(4.0, 0.0));
        let (c1, c2, c3) = (
            Point::new(4.0, 2.0),
            Point::new(10.0, 2.0),
            Point::new(10.0, 0.0),
        );
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .quad_to(q1, q2)
            .cubic_to(c1, c2, c3)
            .line_to(0.0, 5.0)
            .close()
            .move_to(20.0, 20.0)
            .line_to(21.0, 20.0);
        let f = path_fill(path);
        let mut preparer = Preparer::new();
        preparer.transform_commands(&f).unwrap();
        let bound = preparer.count_segments();
        let nq = quad_count((0.0, 0.0), (2.0, 4.0), (4.0, 0.0));
        let nc = cubic_count((4.0, 0.0), (4.0, 2.0), (10.0, 2.0), (10.0, 0.0));
        assert_eq!((nq, nc), (6, 9));
        assert_eq!(preparer.counts, [6, 9]);
        // Two moves and two lines count 1 each, the close 0.
        assert_eq!(bound, 4 + nq + nc);
        assert_eq!(reserve(bound), bound);
        // Here the bound is exact: no vertex collapses.
        let got = Preparer::new().prepare(&f).unwrap();
        assert_eq!(got.segments.len(), bound);
        assert_eq!(got.segments.capacity(), bound);

        // The cap.
        let cap = MAX_SEGMENTS_PER_FILL + 1;
        assert_eq!(reserve(cap - 1), cap - 1);
        assert_eq!(reserve(cap), cap);
        assert_eq!(reserve(cap + 1), cap);
        assert_eq!(reserve(usize::MAX), cap);
        let mut preparer = Preparer::new();
        preparer.transform_commands(&r21_cubics()).unwrap();
        let bound = preparer.count_segments();
        assert!(bound > 3_000_000, "{bound}");
        assert_eq!(reserve(bound), cap);

        // Vertices that collapse when rounded: bound 2 + 200, 2 segments,
        // so the output is shrunk to fit.
        let mut path = Path::new();
        path.move_to(0.0, 0.0).line_to(1.0, 0.0);
        for _ in 0..200 {
            path.line_to(1.001, 0.0);
        }
        let got = Preparer::new().prepare(&path_fill(path)).unwrap();
        assert_eq!(got.segments.len(), 2);
        assert!(got.segments.capacity() < 4, "{}", got.segments.capacity());
        // At exactly half the capacity it is shrunk too: bound 4, two
        // segments.
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .line_to(1.0, 0.0)
            .line_to(1.0, 0.0)
            .line_to(1.0, 0.0);
        let got = Preparer::new().prepare(&path_fill(path)).unwrap();
        assert_eq!(got.segments.len(), 2);
        assert!(got.segments.capacity() < 4, "{}", got.segments.capacity());
    }

    /// A fill after one that failed midway (R21 in pass 3, with counts
    /// and vertices in the scratch; R17 in pass 1, with some commands)
    /// gives what the one-shot `prepare` gives.
    /// Mutation run: the three `clear()` calls at the start of
    /// `Preparer::prepare` removed: this test failed; restored.
    #[test]
    fn scratch_cleared_after_an_error() {
        let mut curves = Path::new();
        curves
            .move_to(1.0, 1.0)
            .quad_to(Point::new(10.0, 0.0), Point::new(20.0, 8.0))
            .cubic_to(
                Point::new(25.0, 30.0),
                Point::new(5.0, 40.0),
                Point::new(1.0, 12.0),
            );
        let good = path_fill(curves);
        let want = prepare(&good);
        assert!(want.as_ref().is_ok_and(|f| f.segments.len() > 3));
        let mut late_r17 = Path::new();
        late_r17
            .move_to(0.0, 0.0)
            .quad_to(Point::new(3.0, 9.0), Point::new(6.0, 0.0))
            .line_to(1.0e6, 0.0);
        let mut preparer = Preparer::new();
        for bad in [r21_cubics(), path_fill(late_r17)] {
            assert!(preparer.prepare(&bad).is_err());
            assert_eq!(preparer.prepare(&good), want);
        }
    }

    /// The scratch keeps its capacity across fills, a smaller fill
    /// included, and `release_scratch` frees it.
    /// Mutation runs: `release_scratch` doing nothing, and pass 3's
    /// vertex list not taken back after the build; each failed this test;
    /// restored.
    #[test]
    fn scratch_kept_across_fills_and_released() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .cubic_to(
                Point::new(0.0, 50.0),
                Point::new(60.0, 50.0),
                Point::new(60.0, 0.0),
            )
            .line_to(30.0, -10.0);
        let big = path_fill(path);
        let small = path_fill({
            let mut p = Path::new();
            p.move_to(0.0, 0.0).line_to(1.0, 1.0);
            p
        });
        let mut preparer = Preparer::new();
        let capacities = |p: &Preparer| {
            (
                p.commands.capacity(),
                p.counts.capacity(),
                p.vertices.capacity(),
            )
        };
        assert_eq!(capacities(&preparer), (0, 0, 0));
        preparer.prepare(&big).unwrap();
        let after_big = capacities(&preparer);
        assert!(after_big.0 >= 3 && after_big.1 >= 1, "{after_big:?}");
        // The cubic alone stores more than 50 vertices in one subpath.
        assert!(after_big.2 > 50, "{after_big:?}");
        preparer.prepare(&small).unwrap();
        assert_eq!(capacities(&preparer), after_big);
        preparer.release_scratch();
        assert_eq!(capacities(&preparer), (0, 0, 0));
        assert_eq!(preparer.prepare(&big), prepare(&big));
    }
}
