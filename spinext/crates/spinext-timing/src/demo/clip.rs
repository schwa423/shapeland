// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's clipper (design/013, "Clipping oversized fills"), macOS
//! only (it needs `spinext-core`), pure: no window, no GPU. It is the
//! demo's code, not `spinext-core`'s and not the SPEC's.
//!
//! An oversized fill (one whose control points, transformed by L relative
//! to its anchor, reach more than 2^14 px from it: [`OVERSIZED_PX`]) is
//! prepared here in place of `spinext_core::prepare`, against the guard
//! rectangle G ([`super::view::Guard`]) with origin O:
//!
//! 1. **Vertices**: R18 to R20 in this module's own copy of the formulas
//!    (f64, the same order of operations, `f64::sqrt` correctly rounded),
//!    on the anchored, phase-shifted path with M = L, giving subpixel
//!    vertices as i64 with no R17 or R20 range check; then 32·(d − O) is
//!    added. A curve whose transformed control box misses G grown by one
//!    subpixel is not evaluated: its chord stands for it.
//!    [`prepare_copy`] runs this copy alone, and [`copy_matches_prepare`]
//!    compares it with `prepare` bit for bit.
//! 2. **Keep**: a segment that meets G's open interior is kept exactly.
//! 3. **Project**: each maximal run of other segments, from A to B, is
//!    replaced by A → π(A), π along the run, π(B) → B, π clamping each
//!    coordinate to G; π of a segment outside G's interior is a polyline
//!    on G's border through the corners whose extended edge lines it
//!    crosses. A subpath with no kept segment becomes its projection.
//! 4. **Range**: a kept segment with an end farther than 2^20 subpixels
//!    from O (R7) is shortened along itself to that box, its new end
//!    rounded (ties toward +∞), and counted ([`Clipped::shortened`]).
//!
//! The winding number at every point of G's interior is unchanged, so
//! every pixel at least one pixel inside G gets the unclipped fill's
//! value, except near a segment step 4 shortened. Integer geometry is
//! exact: intersections are compared as rationals in i128, vertices
//! being bounded by [`MAX_CLIP_SUBPIXELS`].

use spinext_core::limits::{MAX_PREPARED_COORDINATE, SUBPIXELS_PER_PIXEL};
use spinext_core::{
    Fill, FillRule, Path, PathCommand, Point, PreparedFill, Segment, prepare, validate_path,
    validate_prepared_fill,
};

/// A fill is oversized when a control point, transformed by L relative to
/// its anchor, has a coordinate beyond 2^14 px: half R17's 2^15, so that
/// the phase shift and f64 rounding cannot take an unclipped fill past
/// R17.
pub const OVERSIZED_PX: f64 = 16_384.0;

/// The largest |coordinate| of a vertex the clipper takes, subpixels:
/// 2^52, so that every vertex is an exact f64 integer and the products
/// of two differences fit i128 with room.
pub const MAX_CLIP_SUBPIXELS: i64 = 1 << 52;

/// The most points the clipper's flattening evaluates for one fill, a
/// bound on its memory; beyond it the fill is refused with an error.
pub const MAX_EVALUATED_POINTS: usize = 1 << 22;

/// R7's vertex range around O, subpixels.
const RANGE: i64 = MAX_PREPARED_COORDINATE as i64;

/// A subpixel vertex.
type V = [i64; 2];

/// What the clipper works against: G and O in device pixels, and the
/// fill's placement offset d.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// G, device px: x0, y0, x1, y1 (x0 < x1, y0 < y1).
    pub guard: [i64; 4],
    /// O, device px: the clipped raster's offset.
    pub origin: [i64; 2],
    /// d, the fill's placement offset, device px.
    pub offset: [i64; 2],
}

/// A clipped fill: its prepared form, relative to O, and how many kept
/// segments step 4 shortened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clipped {
    /// The prepared fill, checked by `validate_prepared_fill`.
    pub fill: PreparedFill,
    /// Kept segments shortened to R7's range (design/013, Q8).
    pub shortened: usize,
}

/// Whether the control points of `path` (relative to its anchor),
/// transformed by `l`, reach beyond [`OVERSIZED_PX`] in either
/// coordinate; also `true` for a point that is not finite.
pub fn is_oversized(path: &Path, l: [[f64; 2]; 2]) -> bool {
    match transformed_box(path, l) {
        Some(b) => b.iter().any(|v| v.is_nan() || v.abs() > OVERSIZED_PX),
        None => false,
    }
}

/// The box (x0, y0, x1, y1) of `path`'s control points transformed by
/// `l` (R18's formulas), px; `None` for a path with no points. A point
/// that is not finite makes the box's entries NaN or infinite.
pub fn transformed_box(path: &Path, l: [[f64; 2]; 2]) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    let mut add = |p: Point| {
        let (x, y) = transform(l, p.x, p.y);
        b = Some(match b {
            None => [x, y, x, y],
            Some(b) => {
                if !(x.is_finite() && y.is_finite()) {
                    [f64::NAN; 4]
                } else {
                    [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
                }
            }
        });
    };
    for c in &path.commands {
        match *c {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => add(p),
            PathCommand::QuadTo(c, p) => {
                add(c);
                add(p);
            }
            PathCommand::CubicTo(c1, c2, p) => {
                add(c1);
                add(c2);
                add(p);
            }
            PathCommand::Close => {}
        }
    }
    b.map(|b| {
        if b.iter().all(|v| v.is_finite()) {
            b
        } else {
            [f64::NAN; 4]
        }
    })
}

/// R18: x' = (m00·x) + (m01·y), y' = (m10·x) + (m11·y).
pub(super) fn transform(l: [[f64; 2]; 2], x: f64, y: f64) -> (f64, f64) {
    ((l[0][0] * x) + (l[0][1] * y), (l[1][0] * x) + (l[1][1] * y))
}

/// R19's count from r: max(1, ceil(r)); an error past
/// [`MAX_EVALUATED_POINTS`].
fn wang_count(r: f64) -> Result<usize, String> {
    let c = r.ceil();
    if c.is_nan() || c > MAX_EVALUATED_POINTS as f64 {
        return Err(format!(
            "a curve needs {c} segments, more than the clipper evaluates ({MAX_EVALUATED_POINTS})"
        ));
    }
    Ok((c as usize).max(1))
}

/// R19: a quadratic's count, n = max(1, ceil(sqrt(m·4))).
fn quad_count(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) -> Result<usize, String> {
    let ux = (p0.0 - (2.0 * p1.0)) + p2.0;
    let uy = (p0.1 - (2.0 * p1.1)) + p2.1;
    let m = ((ux * ux) + (uy * uy)).sqrt();
    wang_count((m * 4.0).sqrt())
}

/// R19: a cubic's count, n = max(1, ceil(sqrt(m·12))), m the larger of
/// |u| and |v|.
fn cubic_count(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
) -> Result<usize, String> {
    let ux = (p0.0 - (2.0 * p1.0)) + p2.0;
    let uy = (p0.1 - (2.0 * p1.1)) + p2.1;
    let vx = (p1.0 - (2.0 * p2.0)) + p3.0;
    let vy = (p1.1 - (2.0 * p2.1)) + p3.1;
    let mu = ((ux * ux) + (uy * uy)).sqrt();
    let mv = ((vx * vx) + (vy * vy)).sqrt();
    let m = if mu >= mv { mu } else { mv };
    wang_count((m * 12.0).sqrt())
}

/// R19: t = f64(i) / f64(n), mt = 1 − t.
fn parameter(i: usize, n: usize) -> (f64, f64) {
    let t = (i as f64) / (n as f64);
    (t, 1.0 - t)
}

/// R20: v·32 rounded to an integer, ties toward +∞, as r = floor(s),
/// f = s − r, r + 1 if f ≥ 0.5 else r; an error for a value that is not
/// finite or beyond [`MAX_CLIP_SUBPIXELS`].
fn round_subpixel(v: f64) -> Result<i64, String> {
    let s = v * f64::from(SUBPIXELS_PER_PIXEL);
    if s.is_nan() || s.abs() > MAX_CLIP_SUBPIXELS as f64 {
        return Err(format!("a vertex at {v} px is beyond the clipper's range"));
    }
    let r = s.floor();
    let f = s - r;
    let r = r as i64;
    Ok(if f >= 0.5 { r + 1 } else { r })
}

/// How the vertices are made: the shift added to every point first (the
/// phase, L⁻¹·f), the subpixel offset 32·(d − O) added to every rounded
/// vertex, and the box (subpixels, x0, y0, x1, y1, relative to O) a
/// curve's control box must meet to be evaluated.
struct Vertices {
    shift: Option<[f64; 2]>,
    base: V,
    evaluate_within: Option<[f64; 4]>,
}

/// The subpaths' vertices, each subpath's consecutive equal vertices
/// stored once (R20 drops the segment between them), as `prepare`'s
/// builder keeps them.
fn vertices(path: &Path, l: [[f64; 2]; 2], how: &Vertices) -> Result<Vec<Vec<V>>, String> {
    validate_path(path).map_err(|e| format!("{e:?}"))?;
    if !l.iter().flatten().all(|v| v.is_finite()) {
        return Err(format!("{:?}", spinext_core::Error::NonFiniteTransform));
    }
    let point = |p: Point| -> Result<(f64, f64), String> {
        let (x, y) = match how.shift {
            Some(s) => (p.x + s[0], p.y + s[1]),
            None => (p.x, p.y),
        };
        let q = transform(l, x, y);
        if q.0.is_finite() && q.1.is_finite() {
            Ok(q)
        } else {
            Err(format!("{:?}", spinext_core::Error::NonFiniteTransform))
        }
    };
    let mut subpaths: Vec<Vec<V>> = Vec::new();
    let mut cur: Vec<V> = Vec::new();
    let mut evaluated = 0usize;
    let emit = |cur: &mut Vec<V>, q: (f64, f64)| -> Result<(), String> {
        let v = [
            round_subpixel(q.0)? + how.base[0],
            round_subpixel(q.1)? + how.base[1],
        ];
        if !v.iter().all(|c| c.abs() <= MAX_CLIP_SUBPIXELS) {
            return Err(format!("a vertex at {v:?} is beyond the clipper's range"));
        }
        if cur.last() != Some(&v) {
            cur.push(v);
        }
        Ok(())
    };
    // Whether a curve with these control points is evaluated: its box in
    // subpixels relative to O meets the evaluation box.
    let evaluate = |pts: &[(f64, f64)]| -> bool {
        let Some(g) = how.evaluate_within else {
            return true;
        };
        let sub = f64::from(SUBPIXELS_PER_PIXEL);
        let (bx, by) = (how.base[0] as f64, how.base[1] as f64);
        let xs = pts.iter().map(|p| p.0 * sub + bx);
        let ys = pts.iter().map(|p| p.1 * sub + by);
        let (x0, x1) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v), b.max(v))
        });
        let (y0, y1) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v), b.max(v))
        });
        !(x1 < g[0] || x0 > g[2] || y1 < g[1] || y0 > g[3])
    };
    let mut current = (0.0, 0.0);
    let finish = |cur: &mut Vec<V>, subpaths: &mut Vec<Vec<V>>| {
        if !cur.is_empty() {
            subpaths.push(std::mem::take(cur));
        }
    };
    for cmd in &path.commands {
        match *cmd {
            PathCommand::MoveTo(p) => {
                finish(&mut cur, &mut subpaths);
                current = point(p)?;
                emit(&mut cur, current)?;
            }
            PathCommand::LineTo(p) => {
                current = point(p)?;
                emit(&mut cur, current)?;
            }
            PathCommand::QuadTo(c, p) => {
                let (p0, p1, p2) = (current, point(c)?, point(p)?);
                if evaluate(&[p0, p1, p2]) {
                    let n = quad_count(p0, p1, p2)?;
                    evaluated += n;
                    if evaluated > MAX_EVALUATED_POINTS {
                        return Err(too_many(evaluated));
                    }
                    for i in 1..n {
                        let (t, mt) = parameter(i, n);
                        let a = mt * mt;
                        let b = (2.0 * mt) * t;
                        let c = t * t;
                        let x = ((a * p0.0) + (b * p1.0)) + (c * p2.0);
                        let y = ((a * p0.1) + (b * p1.1)) + (c * p2.1);
                        emit(&mut cur, (x, y))?;
                    }
                }
                emit(&mut cur, p2)?;
                current = p2;
            }
            PathCommand::CubicTo(c1, c2, p) => {
                let (p0, p1, p2, p3) = (current, point(c1)?, point(c2)?, point(p)?);
                if evaluate(&[p0, p1, p2, p3]) {
                    let n = cubic_count(p0, p1, p2, p3)?;
                    evaluated += n;
                    if evaluated > MAX_EVALUATED_POINTS {
                        return Err(too_many(evaluated));
                    }
                    for i in 1..n {
                        let (t, mt) = parameter(i, n);
                        let a = (mt * mt) * mt;
                        let b = ((3.0 * mt) * mt) * t;
                        let c = ((3.0 * mt) * t) * t;
                        let d = (t * t) * t;
                        let x = (((a * p0.0) + (b * p1.0)) + (c * p2.0)) + (d * p3.0);
                        let y = (((a * p0.1) + (b * p1.1)) + (c * p2.1)) + (d * p3.1);
                        emit(&mut cur, (x, y))?;
                    }
                }
                emit(&mut cur, p3)?;
                current = p3;
            }
            PathCommand::Close => finish(&mut cur, &mut subpaths),
        }
    }
    finish(&mut cur, &mut subpaths);
    Ok(subpaths)
}

fn too_many(n: usize) -> String {
    format!("the fill needs at least {n} points, more than the clipper evaluates")
}

/// A subpath's closed polygon v_0 → ... → v_{k−1} → v_0 as segments,
/// zero-length ones dropped (R20, R22), as `prepare`'s builder makes it.
fn closed(vs: &[V]) -> Vec<(V, V)> {
    let k = vs.len();
    (0..k)
        .map(|i| (vs[i], vs[(i + 1) % k]))
        .filter(|(a, b)| a != b)
        .collect()
}

/// `segments` as R21's segments, each coordinate within R7's range;
/// otherwise an error.
fn to_prepared(segments: &[(V, V)], rule: FillRule) -> Result<PreparedFill, String> {
    let c = |v: i64| -> Result<i32, String> {
        if v.abs() <= RANGE {
            Ok(v as i32)
        } else {
            Err(format!("a vertex coordinate {v} is beyond R7's range"))
        }
    };
    let segments = segments
        .iter()
        .map(|(a, b)| Ok(Segment::new(c(a[0])?, c(a[1])?, c(b[0])?, c(b[1])?)))
        .collect::<Result<Vec<_>, String>>()?;
    let fill = PreparedFill { segments, rule };
    validate_prepared_fill(&fill).map_err(|e| format!("{e:?}"))?;
    Ok(fill)
}

/// The clipper's copy of R18 to R20 alone, on `fill` as `prepare` takes
/// it (its own transform, no shift, no offset, every curve evaluated),
/// with R20's and R21's checks at the end: what `prepare` gives for a
/// fill R17 accepts. Its errors are not `prepare`'s.
pub fn prepare_copy(fill: &Fill) -> Result<PreparedFill, String> {
    let t = fill.transform;
    let l = [[t.m00, t.m01], [t.m10, t.m11]];
    let how = Vertices {
        shift: None,
        base: [0, 0],
        evaluate_within: None,
    };
    let segments: Vec<(V, V)> = vertices(&fill.path, l, &how)?
        .iter()
        .flat_map(|vs| closed(vs))
        .collect();
    to_prepared(&segments, fill.rule)
}

/// Compares the clipper's copy of R18 to R20 ([`prepare_copy`]) with
/// `spinext_core::prepare` on `fill`, segment for segment in order, bit
/// for bit: `Ok` when they are equal, else an error naming the first
/// difference. `fill` must be one `prepare` accepts.
pub fn copy_matches_prepare(fill: &Fill) -> Result<(), String> {
    let want = prepare(fill).map_err(|e| format!("prepare refuses the fill: {e:?}"))?;
    let got = prepare_copy(fill)?;
    if got.rule != want.rule {
        return Err(format!("rule {:?}, prepare's {:?}", got.rule, want.rule));
    }
    if let Some(i) = (0..got.segments.len().max(want.segments.len()))
        .find(|&i| got.segments.get(i) != want.segments.get(i))
    {
        return Err(format!(
            "segment {i}: {:?}, prepare's {:?} ({} segments, prepare's {})",
            got.segments.get(i),
            want.segments.get(i),
            got.segments.len(),
            want.segments.len()
        ));
    }
    Ok(())
}

/// G in subpixels relative to O: x0, y0, x1, y1.
type G = [i64; 4];

/// Whether segment a → b meets G's open interior, exactly: the open
/// parameter intervals where gx0 < x(t) < gx1 and gy0 < y(t) < gy1 meet
/// each other within [0, 1].
fn meets_interior(a: V, b: V, g: &G) -> bool {
    // Quick answers: an end inside; a box on one side.
    let inside = |v: V| g[0] < v[0] && v[0] < g[2] && g[1] < v[1] && v[1] < g[3];
    if inside(a) || inside(b) {
        return true;
    }
    if a[0].max(b[0]) <= g[0]
        || a[0].min(b[0]) >= g[2]
        || a[1].max(b[1]) <= g[1]
        || a[1].min(b[1]) >= g[3]
    {
        return false;
    }
    // Rationals num/den with den > 0; None is −∞ for a low end, +∞ for
    // a high end.
    let mut lo: (i128, i128) = (0, 1);
    let mut lo_open = false;
    let mut hi: (i128, i128) = (1, 1);
    let mut hi_open = false;
    for axis in 0..2 {
        let (p, d) = (i128::from(a[axis]), i128::from(b[axis] - a[axis]));
        let (g0, g1) = (i128::from(g[axis]), i128::from(g[axis + 2]));
        if d == 0 {
            if !(g0 < p && p < g1) {
                return false;
            }
            continue;
        }
        // t in ((g0 − p)/d, (g1 − p)/d) for d > 0, swapped for d < 0.
        let (l, h) = if d > 0 {
            ((g0 - p, d), (g1 - p, d))
        } else {
            ((p - g1, -d), (p - g0, -d))
        };
        if cmp(l, lo) >= 0 {
            lo = l;
            lo_open = true;
        }
        if cmp(h, hi) <= 0 {
            hi = h;
            hi_open = true;
        }
    }
    let c = cmp(lo, hi);
    c < 0 || (c == 0 && !lo_open && !hi_open)
}

/// The sign of p − q for rationals (num, den), den > 0.
fn cmp(p: (i128, i128), q: (i128, i128)) -> i32 {
    let l = p.0 * q.1;
    let r = q.0 * p.1;
    (l > r) as i32 - (l < r) as i32
}

/// π: each coordinate clamped to G.
fn project(v: V, g: &G) -> V {
    [v[0].clamp(g[0], g[2]), v[1].clamp(g[1], g[3])]
}

/// n/d rounded to the nearest integer, ties toward +∞, d > 0.
fn round_div(n: i128, d: i128) -> i128 {
    (2 * n + d).div_euclid(2 * d)
}

/// π along segment u → v (outside G's interior): the corners where it
/// crosses the extended edge lines of G, in order along it, then π(v).
/// π(u) is not included.
fn project_along(u: V, v: V, g: &G, out: &mut Vec<V>) -> Result<(), String> {
    // (t as num/den, corner) per crossing: at most one per edge line of G.
    let mut cross = [((0i128, 1i128), [0i64; 2]); 4];
    let mut crossings = 0;
    for axis in 0..2 {
        let other = 1 - axis;
        let (p, d) = (i128::from(u[axis]), i128::from(v[axis] - u[axis]));
        for edge in [g[axis], g[axis + 2]] {
            let e = i128::from(edge);
            // A strict crossing: u and v on opposite sides of the line.
            if !((p < e && e < p + d) || (p + d < e && e < p)) {
                continue;
            }
            let t = if d > 0 { (e - p, d) } else { (p - e, -d) };
            // The other coordinate at the crossing, as a rational, against
            // G's two edges on that axis.
            let (q, dq) = (i128::from(u[other]), i128::from(v[other] - u[other]));
            let num = q * t.1 + t.0 * dq;
            let den = t.1;
            let low = i128::from(g[other]);
            let high = i128::from(g[other + 2]);
            let c = if num <= low * den {
                low
            } else if num >= high * den {
                high
            } else {
                return Err("the clipper projected a segment that meets G's interior".into());
            };
            let mut corner = [0i64; 2];
            corner[axis] = edge;
            corner[other] = c as i64;
            cross[crossings] = (t, corner);
            crossings += 1;
        }
    }
    let cross = &mut cross[..crossings];
    cross.sort_by(|a, b| cmp(a.0, b.0).cmp(&0));
    out.extend(cross.iter().map(|&(_, c)| c));
    out.push(project(v, g));
    Ok(())
}

/// Step 4: kept segment a → b shortened to R7's box around O where an end
/// lies outside it, each new end the point where the segment leaves the
/// box, rounded (ties toward +∞) and clamped into it; whether it changed.
fn shorten(a: V, b: V) -> (V, V, bool) {
    let in_box = |v: V| v[0].abs() <= RANGE && v[1].abs() <= RANGE;
    if in_box(a) && in_box(b) {
        return (a, b, false);
    }
    let r = i128::from(RANGE);
    // Liang–Barsky over the closed box: t_in = max of lower bounds, t_out
    // = min of upper bounds, as rationals.
    let mut lo: (i128, i128) = (0, 1);
    let mut hi: (i128, i128) = (1, 1);
    for axis in 0..2 {
        let (p, d) = (i128::from(a[axis]), i128::from(b[axis] - a[axis]));
        if d == 0 {
            continue;
        }
        let (l, h) = if d > 0 {
            ((-r - p, d), (r - p, d))
        } else {
            ((p - r, -d), (p + r, -d))
        };
        if cmp(l, lo) > 0 {
            lo = l;
        }
        if cmp(h, hi) < 0 {
            hi = h;
        }
    }
    let at = |t: (i128, i128)| -> V {
        let c = |axis: usize| {
            let (p, d) = (i128::from(a[axis]), i128::from(b[axis] - a[axis]));
            (round_div(p * t.1 + t.0 * d, t.1).clamp(-r, r)) as i64
        };
        [c(0), c(1)]
    };
    let na = if in_box(a) { a } else { at(lo) };
    let nb = if in_box(b) { b } else { at(hi) };
    (na, nb, true)
}

/// Clips the closed subpath `vs` (its vertices) against `g`: steps 2 to
/// 4. Appends its segments to `out`; returns how many kept segments were
/// shortened.
fn clip_subpath(vs: &[V], g: &G, out: &mut Vec<(V, V)>) -> Result<usize, String> {
    let segs = closed(vs);
    if segs.is_empty() {
        return Ok(0);
    }
    let n = segs.len();
    let kept: Vec<bool> = segs.iter().map(|&(a, b)| meets_interior(a, b, g)).collect();
    let mut poly: Vec<V> = Vec::with_capacity(n + 8);
    let mut shortened = 0;
    match kept.iter().position(|&k| k) {
        None => {
            // No kept segment: the subpath's projection, a loop on G's
            // border.
            poly.push(project(segs[0].0, g));
            for &(a, b) in &segs {
                project_along(a, b, g, &mut poly)?;
            }
        }
        Some(first) => {
            // Each kept segment, then the run after it up to the next.
            let mut i = first;
            let mut done = 0;
            // The run after a kept segment, one buffer for all of them.
            let mut run: Vec<V> = Vec::new();
            while done < n {
                let (a, b) = segs[i];
                let (na, nb, cut) = shorten(a, b);
                shortened += usize::from(cut);
                poly.push(na);
                poly.push(nb);
                done += 1;
                // The run: original vertices from b to the next kept
                // segment's start, between the shortened ends.
                run.clear();
                run.extend([nb, b]);
                let mut j = (i + 1) % n;
                while !kept[j] {
                    run.push(segs[j].1);
                    j = (j + 1) % n;
                    done += 1;
                }
                let (next_a, next_b) = segs[j];
                let next_start = shorten(next_a, next_b).0;
                run.push(next_start);
                run.dedup();
                if run.len() > 1 {
                    poly.push(project(run[0], g));
                    for w in run.windows(2) {
                        project_along(w[0], w[1], g, &mut poly)?;
                    }
                    poly.push(*run.last().expect("a run of two or more"));
                }
                i = j;
                if done >= n {
                    break;
                }
            }
        }
    }
    poly.dedup();
    while poly.len() > 1 && poly.first() == poly.last() {
        poly.pop();
    }
    out.extend(closed(&poly));
    Ok(shortened)
}

/// Prepares the oversized fill of `path` (relative to its anchor) and
/// `rule` under the view's L `l`, its points shifted by `shift` (L⁻¹·f,
/// the phase), against `region`'s G: steps 1 to 4 (module docs). The
/// result's segments are relative to O, where the raster is placed. An
/// invalid path or L, a vertex beyond [`MAX_CLIP_SUBPIXELS`], more than
/// [`MAX_EVALUATED_POINTS`] evaluated points or a result R21 refuses
/// gives an error; nothing panics.
pub fn clip_fill(
    path: &Path,
    rule: FillRule,
    l: [[f64; 2]; 2],
    shift: [f64; 2],
    region: &Region,
) -> Result<Clipped, String> {
    let [gx0, gy0, gx1, gy1] = region.guard;
    if !(gx0 < gx1 && gy0 < gy1) {
        return Err(format!("an empty guard rectangle {:?}", region.guard));
    }
    let sub = i64::from(SUBPIXELS_PER_PIXEL);
    let rel = |v: i64, o: i64| -> Result<i64, String> {
        v.checked_sub(o)
            .and_then(|d| d.checked_mul(sub))
            .filter(|d| d.abs() <= MAX_CLIP_SUBPIXELS)
            .ok_or_else(|| format!("an offset {v} px from O {o} is beyond the clipper's range"))
    };
    let g: G = [
        rel(gx0, region.origin[0])?,
        rel(gy0, region.origin[1])?,
        rel(gx1, region.origin[0])?,
        rel(gy1, region.origin[1])?,
    ];
    if !g.iter().all(|v| v.abs() <= RANGE) {
        return Err(format!(
            "the guard rectangle {:?} is beyond R7's range around O",
            region.guard
        ));
    }
    let base = [
        rel(region.offset[0], region.origin[0])?,
        rel(region.offset[1], region.origin[1])?,
    ];
    if !shift.iter().all(|v| v.is_finite()) {
        return Err(format!("a shift {shift:?} that is not finite"));
    }
    let how = Vertices {
        shift: Some(shift),
        base,
        evaluate_within: Some([
            g[0] as f64 - 1.0,
            g[1] as f64 - 1.0,
            g[2] as f64 + 1.0,
            g[3] as f64 + 1.0,
        ]),
    };
    let mut segments = Vec::new();
    let mut shortened = 0;
    for vs in vertices(path, l, &how)? {
        shortened += clip_subpath(&vs, &g, &mut segments)?;
    }
    Ok(Clipped {
        fill: to_prepared(&segments, rule)?,
        shortened,
    })
}

#[cfg(test)]
mod tests {
    //! Mutations, each run and restored (D-19):
    //! - `project_along` dropping the corners where a segment crosses G's
    //!   extended edge lines: caught by `clipped_frames_equal_unclipped`
    //!   and `random_clipped_frames_equal_unclipped`.
    //! - R20's ties rounded down (`f > 0.5`): caught by
    //!   `the_copy_equals_prepare`.
    //! - step 4's new end truncated instead of rounded: caught by
    //!   `long_kept_segments_are_shortened`.
    //! - no curve evaluated (every curve its chord): caught by
    //!   `clipped_frames_equal_unclipped`,
    //!   `random_clipped_frames_equal_unclipped` and
    //!   `an_invalid_fill_is_an_error`.

    use spinext_core::{
        Color, Frame, Instance, Rect, Renderer, SurfaceSize, Target, TileSize, Transform,
    };
    use spinext_cpu::CpuRenderer;

    use super::*;

    fn pt(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// A polygon path of `pts`, closed.
    fn polygon(pts: &[(f64, f64)]) -> Path {
        let mut p = Path::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 {
                p.move_to(x, y);
            } else {
                p.line_to(x, y);
            }
        }
        p.close();
        p
    }

    /// Hand-written paths: lines, quadratics, cubics, several subpaths,
    /// an unclosed one, a single point, repeated points.
    fn paths() -> Vec<(&'static str, Path)> {
        let mut curves = Path::new();
        curves
            .move_to(-20.0, -10.0)
            .cubic_to(pt(40.0, -60.0), pt(70.0, 50.0), pt(10.0, 30.0))
            .quad_to(pt(-30.0, 60.0), pt(-25.0, 5.0))
            .line_to(-20.0, -10.0)
            .close()
            .move_to(3.0, 3.0)
            .cubic_to(pt(3.0, 3.0), pt(3.0, 3.0), pt(3.0, 3.0))
            .move_to(5.5, 1.25)
            .line_to(5.5, 1.25)
            .line_to(9.75, -4.0)
            .quad_to(pt(12.0, 12.0), pt(0.1, 0.2));
        let mut point = Path::new();
        point.move_to(1.0, 1.0);
        vec![
            (
                "triangle",
                polygon(&[(-7.3, -5.1), (8.9, -2.2), (0.4, 9.7)]),
            ),
            ("curves", curves),
            ("point", point),
            ("empty", Path::new()),
        ]
    }

    /// The copy of R18 to R20 equals `prepare` bit for bit on the
    /// hand-written paths under transforms R17 accepts: the identity, a
    /// scale, a rotation with a scale, a shear, a mirror, a singular one,
    /// each with both rules.
    #[test]
    fn the_copy_equals_prepare() {
        let (s, c) = 0.7f64.sin_cos();
        let transforms = [
            Transform::IDENTITY,
            Transform::scale(37.25),
            Transform::new(13.0 * c, -13.0 * s, 13.0 * s, 13.0 * c),
            Transform::new(3.0, 1.7, -0.4, 2.2),
            Transform::new(-1.0, 0.0, 0.0, 1.0),
            Transform::new(1.0, 2.0, 2.0, 4.0),
            Transform::new(1e-3, 0.0, 0.0, 1e-3),
        ];
        let mut n = 0;
        for (name, path) in paths() {
            for t in transforms {
                for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                    let fill = Fill {
                        path: path.clone(),
                        rule,
                        transform: t,
                    };
                    copy_matches_prepare(&fill).unwrap_or_else(|e| panic!("{name} {t:?}: {e}"));
                    n += prepare(&fill).unwrap().segments.len();
                }
            }
        }
        assert!(n > 1000, "{n} segments compared");
    }

    /// The comparison sees a difference: a fill whose copy differs from
    /// `prepare` would be reported. Here `prepare` refuses the fill, which
    /// is an error too.
    #[test]
    fn the_comparison_reports_refusals() {
        let fill = Fill {
            path: polygon(&[(0.0, 0.0), (1e6, 0.0), (0.0, 1.0)]),
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        };
        assert!(copy_matches_prepare(&fill).unwrap_err().contains("refuses"));
    }

    const VIEW: SurfaceSize = SurfaceSize::new(64, 48);

    /// G around the 64 × 48 view: x −32 to 96, y −24 to 72; O (32, 24).
    fn region(offset: [i64; 2]) -> Region {
        Region {
            guard: [-32, -24, 96, 72],
            origin: [32, 24],
            offset,
        }
    }

    /// One fill drawn at `offset` on the view, opaque, by `cpu`.
    fn draw(fill: PreparedFill, offset: [i64; 2]) -> Vec<u8> {
        let mut r = CpuRenderer::new();
        let id = r.rasterize_all(&[fill]).unwrap()[0];
        let surface = Rect::of_surface(VIEW);
        let frame = Frame {
            size: VIEW,
            background: Color::TRANSPARENT,
            instances: vec![Instance {
                raster: id,
                dx: offset[0] as i32,
                dy: offset[1] as i32,
                color: Color::new(255, 255, 255, 255),
                opacity: 255,
                clip: surface,
                group: 0,
            }],
            groups: vec![],
            damage: vec![surface],
            paints: Vec::new(),
        };
        let mut t = Target::new(VIEW);
        r.render(&frame, TileSize::T8, &mut t).unwrap();
        t.into_bytes()
    }

    /// The unclipped fill's view and the clipped fill's, with the clipped
    /// fill's segment count and shortened count.
    fn both(
        path: &Path,
        rule: FillRule,
        l: [[f64; 2]; 2],
        shift: [f64; 2],
        offset: [i64; 2],
    ) -> (Vec<u8>, Vec<u8>, Clipped) {
        let shifted = spinext_testkit::scene::map_points(path, |q| {
            Point::new(q.x + shift[0], q.y + shift[1])
        });
        let whole = prepare(&Fill {
            path: shifted,
            rule,
            transform: Transform::new(l[0][0], l[0][1], l[1][0], l[1][1]),
        })
        .unwrap();
        let clipped = clip_fill(path, rule, l, shift, &region(offset)).unwrap();
        let want = draw(whole, offset);
        let got = draw(clipped.fill.clone(), [32, 24]);
        (want, got, clipped)
    }

    fn assert_same(name: &str, want: &[u8], got: &[u8]) {
        if want != got {
            let n = want
                .chunks(4)
                .zip(got.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            panic!("{name}: the clipped fill differs at {n} pixels");
        }
    }

    /// Hand-written paths crossing G (x −32 to 96, y −24 to 72 at offset
    /// (32, 24), so −64 to 64 and −48 to 48 relative to it), in px at
    /// L = identity.
    fn crossing() -> Vec<(&'static str, Path)> {
        let mut cubic = Path::new();
        cubic
            .move_to(-200.0, -10.0)
            .cubic_to(pt(-50.0, -300.0), pt(150.0, 250.0), pt(220.0, 5.0))
            .line_to(0.0, 120.0)
            .close();
        let mut quad = Path::new();
        quad.move_to(-120.0, 70.0)
            .quad_to(pt(0.0, -260.0), pt(130.0, 60.0))
            .close();
        let mut twice = Path::new();
        twice
            .move_to(-150.0, -150.0)
            .line_to(150.0, -150.0)
            .line_to(150.0, 150.0)
            .line_to(-150.0, 150.0)
            .line_to(-150.0, -120.0)
            .line_to(10.0, -100.0)
            .line_to(130.0, -100.0)
            .line_to(120.0, 100.0)
            .line_to(-100.0, 100.0)
            .close();
        let mut outside = polygon(&[(-60.0, -10.0), (70.0, -5.0), (5.0, 30.0)]);
        outside
            .move_to(200.0, 200.0)
            .line_to(300.0, 210.0)
            .line_to(250.0, 300.0)
            .close()
            .move_to(-300.0, -100.0)
            .line_to(-100.0, -300.0)
            .line_to(-80.0, -80.0)
            .close();
        let mut opposite = polygon(&[(-90.0, -70.0), (90.0, -70.0), (90.0, 70.0), (-90.0, 70.0)]);
        opposite
            .move_to(-80.0, -20.0)
            .line_to(-80.0, 20.0)
            .line_to(80.0, 20.0)
            .line_to(80.0, -20.0)
            .close();
        let mut chord = Path::new();
        chord
            .move_to(-100.0, -40.0)
            .line_to(100.0, -40.0)
            .line_to(100.0, 40.0)
            // A cubic wholly right of G, replaced by its chord.
            .cubic_to(pt(400.0, 60.0), pt(400.0, 200.0), pt(110.0, 80.0))
            .line_to(-100.0, 40.0)
            .close();
        vec![
            (
                "each edge",
                polygon(&[(-100.0, 2.0), (3.0, -90.0), (110.0, -1.0), (4.0, 95.0)]),
            ),
            (
                "corners diagonally",
                polygon(&[(-200.0, -190.0), (190.0, 200.0), (180.0, 220.0)]),
            ),
            (
                "encloses the view",
                polygon(&[(-500.0, -400.0), (600.0, -300.0), (0.0, 700.0)]),
            ),
            (
                "enclosing, reversed",
                polygon(&[(0.0, 700.0), (600.0, -300.0), (-500.0, -400.0)]),
            ),
            (
                "a star",
                polygon(&[
                    (0.0, -150.0),
                    (60.0, 120.0),
                    (-140.0, -40.0),
                    (140.0, -40.0),
                    (-60.0, 120.0),
                ]),
            ),
            ("a cubic", cubic),
            ("a quadratic", quad),
            ("winding twice", twice),
            ("a subpath outside", outside),
            ("opposite subpaths", opposite),
            ("a chord", chord),
            (
                "inside only",
                polygon(&[(-10.0, -10.0), (20.0, -5.0), (0.0, 15.0)]),
            ),
        ]
    }

    /// The clipped fill's frame equals the unclipped fill's on every
    /// pixel of the view, through `cpu`, for NonZero and EvenOdd, under
    /// the identity, a rotation with a phase shift, and a shear.
    #[test]
    fn clipped_frames_equal_unclipped() {
        let (s, c) = 0.3f64.sin_cos();
        let views = [
            ("identity", [[1.0, 0.0], [0.0, 1.0]], [0.0, 0.0], [32, 24]),
            (
                "rotation and phase",
                [[1.3 * c, -1.3 * s], [1.3 * s, 1.3 * c]],
                [0.21, -0.37],
                [29, 30],
            ),
            ("shear", [[1.0, 0.6], [0.0, 1.0]], [-0.4, 0.1], [40, 17]),
        ];
        for (name, path) in crossing() {
            for (vname, l, shift, offset) in views {
                for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                    let (want, got, clipped) = both(&path, rule, l, shift, offset);
                    assert_eq!(clipped.shortened, 0);
                    assert_same(&format!("{name}, {vname}, {rule:?}"), &want, &got);
                }
            }
        }
    }

    /// A small seeded generator (SplitMix64).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// Random paths of lines, quadratics and cubics over a box several
    /// times G's, under random rotations, scales, shears and phases: the
    /// clipped frame equals the unclipped one, both rules.
    #[test]
    fn random_clipped_frames_equal_unclipped() {
        let mut rng = Rng(2026);
        for case in 0..300 {
            let mut path = Path::new();
            let r = rng.range(60.0, 400.0);
            for _ in 0..1 + rng.next() % 3 {
                path.move_to(rng.range(-r, r), rng.range(-r, r));
                for _ in 0..1 + rng.next() % 7 {
                    let p = |rng: &mut Rng| pt(rng.range(-r, r), rng.range(-r, r));
                    match rng.next() % 3 {
                        0 => {
                            let q = p(&mut rng);
                            path.line_to(q.x, q.y);
                        }
                        1 => {
                            let (a, b) = (p(&mut rng), p(&mut rng));
                            path.quad_to(a, b);
                        }
                        _ => {
                            let (a, b, d) = (p(&mut rng), p(&mut rng), p(&mut rng));
                            path.cubic_to(a, b, d);
                        }
                    }
                }
                if rng.next().is_multiple_of(2) {
                    path.close();
                }
            }
            let (z, a, h) = (
                rng.range(0.5, 2.0),
                rng.range(-3.2, 3.2),
                rng.range(-1.0, 1.0),
            );
            let (s, c) = a.sin_cos();
            let l = [[z * c, z * c * h - z * s], [z * s, z * s * h + z * c]];
            let shift = [rng.range(-0.5, 0.5), rng.range(-0.5, 0.5)];
            let offset = [(rng.next() % 64) as i64 - 16, (rng.next() % 48) as i64 - 12];
            for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                let (want, got, _) = both(&path, rule, l, shift, offset);
                assert_same(&format!("case {case} {rule:?}"), &want, &got);
            }
        }
    }

    /// Every vertex the projection adds lies on G's border: for a path
    /// with no segment meeting G's interior, the clipped fill is a loop
    /// on the border.
    #[test]
    fn projections_lie_on_the_border() {
        let path = polygon(&[
            (-300.0, -300.0),
            (300.0, -250.0),
            (280.0, 300.0),
            (-310.0, 280.0),
        ]);
        // Under a rotation of 0.4 it encloses the view: every segment is
        // outside G, so the result is G's border, wound once.
        let (s, c) = 0.4f64.sin_cos();
        let clipped = clip_fill(
            &path,
            FillRule::NonZero,
            [[c, -s], [s, c]],
            [0.0, 0.0],
            &region([32, 24]),
        )
        .unwrap();
        let on_border = |x: i32, y: i32| {
            (x.abs() == 64 * 32 && y.abs() <= 48 * 32) || (y.abs() == 48 * 32 && x.abs() <= 64 * 32)
        };
        assert!(!clipped.fill.segments.is_empty());
        for s in &clipped.fill.segments {
            assert!(on_border(s.x0, s.y0) && on_border(s.x1, s.y1), "{s:?}");
        }
        // Its signed area is G's, 128 × 96 px, in subpixels squared.
        let area2: i64 = clipped
            .fill
            .segments
            .iter()
            .map(|s| i64::from(s.x0) * i64::from(s.y1) - i64::from(s.x1) * i64::from(s.y0))
            .sum();
        assert_eq!(area2.abs(), 2 * (128 * 32) * (96 * 32));
    }

    /// Step 4: kept segments reaching some 50,000 px from O, past R7's
    /// 2^15 px, are shortened to R7's range around O and counted, every
    /// vertex in range. The unclipped fill is placed at d = (20032, 24),
    /// 20,000 px from O, where R17 accepts it. Where both new ends fall on
    /// lattice points of their lines the view is the unclipped fill's
    /// exactly; where they are rounded it differs on a few pixels the
    /// segments cross, by at most 4 coverage levels: a cut (R24) moved by
    /// one subpixel changes a pixel's area by up to 32 of 2048 (design/013,
    /// "Clipping oversized fills"; D-62).
    #[test]
    fn long_kept_segments_are_shortened() {
        let l = [[1.0, 0.0], [0.0, 1.0]];
        let d = [20_032, 24];
        // Thin wedges whose two long edges cross the view, through about
        // (−20000, 0) and (−20000, 20) relative to d: slopes 3/8 and
        // 386/1024, meeting x = 2^15 px from O on lattice points; then
        // slopes 0.4 and about 0.401, meeting it between them.
        let exact = polygon(&[
            (-30_016.0, -3_756.0),
            (30_000.0, 18_750.0),
            (30_000.0, 18_867.218_75),
        ]);
        let rounded = polygon(&[
            (-30_000.0, -4_000.0),
            (30_000.0, 20_000.0),
            (30_000.0, 20_060.0),
        ]);
        for (name, path, most) in [("exact", exact, 0), ("rounded", rounded, 4)] {
            let clipped = clip_fill(&path, FillRule::NonZero, l, [0.0, 0.0], &region(d)).unwrap();
            assert_eq!(clipped.shortened, 2, "{name}");
            let whole = prepare(&Fill {
                path,
                rule: FillRule::NonZero,
                transform: Transform::new(l[0][0], l[0][1], l[1][0], l[1][1]),
            })
            .unwrap();
            let (want, got) = (draw(whole, d), draw(clipped.fill, [32, 24]));
            assert!(
                want.chunks(4).filter(|p| p[3] != 0).count() > 300,
                "{name}: the wedge crosses the view"
            );
            let differ = want
                .chunks(4)
                .zip(got.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(differ <= 20, "{name}: {differ} pixels differ");
            for (a, b) in want.iter().zip(&got) {
                assert!(a.abs_diff(*b) <= most, "{name}: {a} against {b}");
            }
        }
    }

    /// An invalid fill gives an error, never a panic: a path that breaks
    /// R9, an L or a shift that is not finite, a point that is not
    /// finite, a vertex beyond the clipper's range, an empty G.
    #[test]
    fn an_invalid_fill_is_an_error() {
        let ok = polygon(&[(0.0, 0.0), (100.0, 0.0), (0.0, 100.0)]);
        let id = [[1.0, 0.0], [0.0, 1.0]];
        let mut bad_grammar = Path::new();
        bad_grammar.line_to(1.0, 1.0);
        let nan_point = polygon(&[(0.0, 0.0), (f64::NAN, 0.0), (0.0, 1.0)]);
        let far = polygon(&[(0.0, 0.0), (1e300, 0.0), (0.0, 1.0)]);
        type Case<'a> = (&'a str, &'a Path, [[f64; 2]; 2], [f64; 2], Region);
        let cases: Vec<Case> = vec![
            ("grammar", &bad_grammar, id, [0.0, 0.0], region([0, 0])),
            (
                "L",
                &ok,
                [[f64::NAN, 0.0], [0.0, 1.0]],
                [0.0, 0.0],
                region([0, 0]),
            ),
            ("shift", &ok, id, [f64::INFINITY, 0.0], region([0, 0])),
            ("point", &nan_point, id, [0.0, 0.0], region([0, 0])),
            ("range", &far, id, [0.0, 0.0], region([0, 0])),
            ("offset", &ok, id, [0.0, 0.0], region([i64::MAX, 0])),
            (
                "empty G",
                &ok,
                id,
                [0.0, 0.0],
                Region {
                    guard: [5, 0, 5, 10],
                    ..region([0, 0])
                },
            ),
        ];
        for (name, path, l, shift, region) in cases {
            assert!(
                clip_fill(path, FillRule::NonZero, l, shift, &region).is_err(),
                "{name}"
            );
        }
        // A huge curve meeting G needs too many points: an error.
        let mut huge = Path::new();
        huge.move_to(0.0, 0.0)
            .cubic_to(pt(1e13, 1e13), pt(-1e13, 1e13), pt(1.0, 0.0))
            .close();
        assert!(clip_fill(&huge, FillRule::NonZero, id, [0.0, 0.0], &region([32, 24])).is_err());
    }
}

#[cfg(test)]
mod reference_tests {
    //! The clipper's subpath step against a reference form of it:
    //! `project_along` collecting its crossings in a `Vec` made per edge,
    //! and `clip_subpath` a new run `Vec` per kept segment.
    //!
    //! Mutations, each run and restored (D-19): `project_along`'s
    //! crossings sorted in reverse (`cmp(b.0, a.0)`): caught by
    //! `subpaths_equal_the_reference`; its last crossing dropped (`out`
    //! extended with all but the last): caught by the same; the run
    //! buffer not cleared between kept segments: caught by the same.

    use super::*;

    fn project_along_reference(u: V, v: V, g: &G, out: &mut Vec<V>) -> Result<(), String> {
        let mut cross: Vec<((i128, i128), V)> = Vec::with_capacity(4);
        for axis in 0..2 {
            let other = 1 - axis;
            let (p, d) = (i128::from(u[axis]), i128::from(v[axis] - u[axis]));
            for edge in [g[axis], g[axis + 2]] {
                let e = i128::from(edge);
                if !((p < e && e < p + d) || (p + d < e && e < p)) {
                    continue;
                }
                let t = if d > 0 { (e - p, d) } else { (p - e, -d) };
                let (q, dq) = (i128::from(u[other]), i128::from(v[other] - u[other]));
                let num = q * t.1 + t.0 * dq;
                let den = t.1;
                let low = i128::from(g[other]);
                let high = i128::from(g[other + 2]);
                let c = if num <= low * den {
                    low
                } else if num >= high * den {
                    high
                } else {
                    return Err("the clipper projected a segment that meets G's interior".into());
                };
                let mut corner = [0i64; 2];
                corner[axis] = edge;
                corner[other] = c as i64;
                cross.push((t, corner));
            }
        }
        cross.sort_by(|a, b| cmp(a.0, b.0).cmp(&0));
        out.extend(cross.into_iter().map(|(_, c)| c));
        out.push(project(v, g));
        Ok(())
    }

    fn clip_subpath_reference(vs: &[V], g: &G, out: &mut Vec<(V, V)>) -> Result<usize, String> {
        let segs = closed(vs);
        if segs.is_empty() {
            return Ok(0);
        }
        let n = segs.len();
        let kept: Vec<bool> = segs.iter().map(|&(a, b)| meets_interior(a, b, g)).collect();
        let mut poly: Vec<V> = Vec::with_capacity(n + 8);
        let mut shortened = 0;
        match kept.iter().position(|&k| k) {
            None => {
                poly.push(project(segs[0].0, g));
                for &(a, b) in &segs {
                    project_along_reference(a, b, g, &mut poly)?;
                }
            }
            Some(first) => {
                let mut i = first;
                let mut done = 0;
                while done < n {
                    let (a, b) = segs[i];
                    let (na, nb, cut) = shorten(a, b);
                    shortened += usize::from(cut);
                    poly.push(na);
                    poly.push(nb);
                    done += 1;
                    let mut run: Vec<V> = vec![nb, b];
                    let mut j = (i + 1) % n;
                    while !kept[j] {
                        run.push(segs[j].1);
                        j = (j + 1) % n;
                        done += 1;
                    }
                    let (next_a, next_b) = segs[j];
                    let next_start = shorten(next_a, next_b).0;
                    run.push(next_start);
                    run.dedup();
                    if run.len() > 1 {
                        poly.push(project(run[0], g));
                        for w in run.windows(2) {
                            project_along_reference(w[0], w[1], g, &mut poly)?;
                        }
                        poly.push(*run.last().expect("a run of two or more"));
                    }
                    i = j;
                    if done >= n {
                        break;
                    }
                }
            }
        }
        poly.dedup();
        while poly.len() > 1 && poly.first() == poly.last() {
            poly.pop();
        }
        out.extend(closed(&poly));
        Ok(shortened)
    }

    /// A small seeded generator (SplitMix64).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        /// An integer in [lo, hi].
        fn int(&mut self, lo: i64, hi: i64) -> i64 {
            lo + (self.next() % (hi - lo + 1) as u64) as i64
        }
    }

    /// A vertex around `g`: on a coarse grid through G's edges (so that
    /// vertices lie on G's edge lines and crossings meet at its corners),
    /// near G, or far beyond R7's range.
    fn vertex(rng: &mut Rng, g: &G) -> V {
        let (w, h) = (g[2] - g[0], g[3] - g[1]);
        match rng.next() % 3 {
            0 => [g[0] + w * rng.int(-3, 4) / 2, g[1] + h * rng.int(-3, 4) / 2],
            1 => [
                rng.int(g[0] - 3 * w, g[2] + 3 * w),
                rng.int(g[1] - 3 * h, g[3] + 3 * h),
            ],
            _ => {
                let far = 4 * RANGE;
                [rng.int(-far, far), rng.int(-far, far)]
            }
        }
    }

    /// Seeded polygons of 1 to 12 vertices around seeded G: the subpath
    /// step's segments, shortened count and errors equal the reference's,
    /// and so do `project_along`'s points for every segment.
    #[test]
    fn subpaths_equal_the_reference() {
        let mut rng = Rng(83);
        let (mut kept, mut projected, mut errors) = (0, 0, 0);
        for _ in 0..20_000 {
            let x0 = rng.int(-4096, 4096);
            let y0 = rng.int(-4096, 4096);
            let g: G = [x0, y0, x0 + rng.int(1, 8192), y0 + rng.int(1, 8192)];
            let n = rng.int(1, 12) as usize;
            let vs: Vec<V> = (0..n).map(|_| vertex(&mut rng, &g)).collect();
            let (mut got, mut want) = (Vec::new(), Vec::new());
            let a = clip_subpath(&vs, &g, &mut got);
            let b = clip_subpath_reference(&vs, &g, &mut want);
            assert_eq!(a, b, "{vs:?} against {g:?}");
            assert_eq!(got, want, "{vs:?} against {g:?}");
            for &(u, v) in &closed(&vs) {
                let (mut p, mut q) = (vec![[7, 7]], vec![[7, 7]]);
                let a = project_along(u, v, &g, &mut p);
                let b = project_along_reference(u, v, &g, &mut q);
                assert_eq!(a, b, "{u:?} to {v:?} against {g:?}");
                assert_eq!(p, q, "{u:?} to {v:?} against {g:?}");
                if a.is_ok() && p.len() > 2 {
                    projected += 1;
                }
                if a.is_err() {
                    errors += 1;
                }
                if meets_interior(u, v, &g) {
                    kept += 1;
                }
            }
        }
        // The cases reach each branch: segments kept, projections with
        // crossings, and projections refused.
        assert!(
            kept > 1000 && projected > 1000 && errors > 100,
            "{kept} {projected} {errors}"
        );
    }
}
