// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Exact per-pixel coverage of filled polygons.
//!
//! [`exact_area`] takes closed polygons with `f64` vertices, read exactly
//! (every finite `f64` is a rational number), and returns for each pixel
//! the exact area of the filled region inside it as a [`BigRational`].
//! Pixel (i, j) covers [i, i+1) × [j, j+1), with y pointing down.
//!
//! # Method
//!
//! The surface is cut into horizontal bands at every y where an edge
//! starts or ends, where two edges cross, where an edge crosses a vertical
//! pixel boundary x = k, and at every pixel row boundary y = k. Inside one
//! band no edge starts, ends or crosses another, so the left-to-right
//! order of edges and the winding of every span between them are fixed,
//! and no edge crosses a column boundary, so the width of filled region in
//! each pixel column is a linear function of y. The integral of a linear
//! function over the band is its value at the band's midpoint times the
//! band's height, which is what is computed, exactly.
//!
//! Speed is not a goal; the cost is roughly cubic in the number of edges.

use std::collections::BTreeSet;
use std::fmt;

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, ToPrimitive, Zero};

/// Which spans of the plane a set of polygons fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    /// Filled where the winding number is not zero.
    NonZero,
    /// Filled where the winding number is odd.
    EvenOdd,
}

impl FillRule {
    fn is_filled(self, winding: i64) -> bool {
        match self {
            Self::NonZero => winding != 0,
            Self::EvenOdd => winding % 2 != 0,
        }
    }
}

/// Invalid input to [`exact_area`].
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// A vertex coordinate is NaN or infinite.
    NonFinite {
        /// Index of the polygon in the input list.
        polygon: usize,
        /// Index of the vertex within that polygon.
        vertex: usize,
        /// The vertex as given.
        point: (f64, f64),
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite {
                polygon,
                vertex,
                point,
            } => write!(
                f,
                "polygon {polygon} vertex {vertex} is not finite: ({}, {})",
                point.0, point.1
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Exact filled area of every pixel of a surface; the result of
/// [`exact_area`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    width: u32,
    height: u32,
    /// Row-major, `width * height` entries.
    areas: Vec<BigRational>,
}

impl Coverage {
    /// Surface width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Surface height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Exact filled area of pixel (x, y), in [0, 1].
    ///
    /// # Panics
    ///
    /// If the pixel is outside the surface.
    pub fn exact(&self, x: u32, y: u32) -> &BigRational {
        assert!(
            x < self.width && y < self.height,
            "pixel ({x}, {y}) outside {}×{} surface",
            self.width,
            self.height
        );
        &self.areas[(y as usize) * (self.width as usize) + x as usize]
    }

    /// Filled area of pixel (x, y) rounded to the nearest `f64`.
    ///
    /// # Panics
    ///
    /// If the pixel is outside the surface.
    pub fn approx(&self, x: u32, y: u32) -> f64 {
        self.exact(x, y)
            .to_f64()
            .expect("an area in [0, 1] always converts to f64")
    }

    /// All exact areas, row-major (index `y * width + x`).
    pub fn areas(&self) -> &[BigRational] {
        &self.areas
    }

    /// Sum of the areas of all pixels.
    pub fn total(&self) -> BigRational {
        self.areas
            .iter()
            .fold(BigRational::zero(), |acc, a| acc + a)
    }
}

/// A non-horizontal polygon edge, stored with y0 < y1.
struct Edge {
    x0: BigRational,
    y0: BigRational,
    x1: BigRational,
    y1: BigRational,
    /// +1 if the polygon traverses this edge with y increasing, else -1.
    dir: i64,
}

impl Edge {
    /// x of the edge's line at height y.
    fn x_at(&self, y: &BigRational) -> BigRational {
        &self.x0 + (y - &self.y0) * (&self.x1 - &self.x0) / (&self.y1 - &self.y0)
    }

    /// True if y lies strictly inside the edge's y extent.
    fn spans(&self, y: &BigRational) -> bool {
        &self.y0 < y && y < &self.y1
    }
}

fn int(n: i64) -> BigRational {
    BigRational::from_integer(BigInt::from(n))
}

/// Computes the exact filled area of every pixel of a `width` × `height`
/// surface.
///
/// Each polygon is a closed list of vertices (the last connects back to
/// the first). Polygons may self-intersect, overlap each other and extend
/// beyond the surface; their winding numbers add. Orientation matters for
/// [`FillRule::NonZero`]. Polygons with fewer than two distinct vertices
/// fill nothing.
pub fn exact_area<P: AsRef<[(f64, f64)]>>(
    polygons: &[P],
    rule: FillRule,
    width: u32,
    height: u32,
) -> Result<Coverage, Error> {
    let edges = collect_edges(polygons)?;
    let w = int(i64::from(width));
    let h = int(i64::from(height));
    let zero = BigRational::zero();

    // Every y at which the band structure can change, limited to the
    // surface's rows.
    let mut cuts: BTreeSet<BigRational> = (0..=height).map(|k| int(i64::from(k))).collect();
    let mut add_cut = |y: BigRational| {
        if zero < y && y < h {
            cuts.insert(y);
        }
    };
    for e in &edges {
        add_cut(e.y0.clone());
        add_cut(e.y1.clone());
        // Crossings of the column boundaries x = k for k in [0, width].
        let (lo, hi) = if e.x0 <= e.x1 {
            (&e.x0, &e.x1)
        } else {
            (&e.x1, &e.x0)
        };
        let k_lo = lo.ceil().max(zero.clone());
        let k_hi = hi.floor().min(w.clone());
        if e.x0 != e.x1 && k_lo <= k_hi {
            let k_lo = k_lo.to_integer().to_u32().expect("clamped to [0, width]");
            let k_hi = k_hi.to_integer().to_u32().expect("clamped to [0, width]");
            for k in k_lo..=k_hi {
                let x = int(i64::from(k));
                add_cut(&e.y0 + (&x - &e.x0) * (&e.y1 - &e.y0) / (&e.x1 - &e.x0));
            }
        }
    }
    for (a_idx, a) in edges.iter().enumerate() {
        for b in &edges[a_idx + 1..] {
            if let Some(y) = crossing_y(a, b) {
                add_cut(y);
            }
        }
    }

    let mut areas = vec![BigRational::zero(); (width as usize) * (height as usize)];
    let half = BigRational::new(BigInt::from(1), BigInt::from(2));
    let cuts: Vec<BigRational> = cuts.into_iter().collect();
    for band in cuts.windows(2) {
        let (y_top, y_bot) = (&band[0], &band[1]);
        let band_h = y_bot - y_top;
        let y_mid = (y_top + y_bot) * &half;
        let row = y_top
            .floor()
            .to_integer()
            .to_usize()
            .expect("bands lie in [0, height]");

        let mut crossings: Vec<(BigRational, i64)> = edges
            .iter()
            .filter(|e| e.spans(&y_mid))
            .map(|e| (e.x_at(&y_mid), e.dir))
            .collect();
        crossings.sort_by(|a, b| a.0.cmp(&b.0));

        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if rule.is_filled(winding) {
                let left = pair[0].0.clone().max(zero.clone());
                let right = pair[1].0.clone().min(w.clone());
                if left < right {
                    add_span(
                        &mut areas[row * width as usize..(row + 1) * width as usize],
                        &left,
                        &right,
                        &band_h,
                    );
                }
            }
        }
    }

    Ok(Coverage {
        width,
        height,
        areas,
    })
}

/// Adds the area of [left, right] × band to the pixels of one row, where
/// 0 ≤ left < right ≤ width.
fn add_span(
    row: &mut [BigRational],
    left: &BigRational,
    right: &BigRational,
    band_h: &BigRational,
) {
    let first = left
        .floor()
        .to_integer()
        .to_usize()
        .expect("left is in [0, width)");
    for (col, area) in row.iter_mut().enumerate().skip(first) {
        let col_left = int(col as i64);
        if &col_left >= right {
            break;
        }
        let col_right = int(col as i64 + 1);
        let l = left.clone().max(col_left);
        let r = right.clone().min(col_right);
        *area += (r - l) * band_h;
    }
}

/// The y at which two edges cross at a single point, if they do.
fn crossing_y(a: &Edge, b: &Edge) -> Option<BigRational> {
    // a: p + t r, b: q + u s, t and u in [0, 1].
    let rx = &a.x1 - &a.x0;
    let ry = &a.y1 - &a.y0;
    let sx = &b.x1 - &b.x0;
    let sy = &b.y1 - &b.y0;
    let denom = &rx * &sy - &ry * &sx;
    if denom.is_zero() {
        // Parallel edges never swap order.
        return None;
    }
    let qpx = &b.x0 - &a.x0;
    let qpy = &b.y0 - &a.y0;
    let t = (&qpx * &sy - &qpy * &sx) / &denom;
    let u = (&qpx * &ry - &qpy * &rx) / &denom;
    let unit = BigRational::zero()..=BigRational::one();
    (unit.contains(&t) && unit.contains(&u)).then(|| &a.y0 + t * ry)
}

fn collect_edges<P: AsRef<[(f64, f64)]>>(polygons: &[P]) -> Result<Vec<Edge>, Error> {
    let mut edges = Vec::new();
    for (pi, poly) in polygons.iter().enumerate() {
        let poly = poly.as_ref();
        let mut pts = Vec::with_capacity(poly.len());
        for (vi, &(x, y)) in poly.iter().enumerate() {
            let non_finite = || Error::NonFinite {
                polygon: pi,
                vertex: vi,
                point: (x, y),
            };
            let x = BigRational::from_float(x).ok_or_else(non_finite)?;
            let y = BigRational::from_float(y).ok_or_else(non_finite)?;
            pts.push((x, y));
        }
        for i in 0..pts.len() {
            let (a, b) = (&pts[i], &pts[(i + 1) % pts.len()]);
            if a.1 == b.1 {
                // Horizontal edges never change the winding of a span.
                continue;
            }
            let (top, bot, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
            edges.push(Edge {
                x0: top.0.clone(),
                y0: top.1.clone(),
                x1: bot.0.clone(),
                y1: bot.1.clone(),
                dir,
            });
        }
    }
    Ok(edges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_traits::Signed;

    fn r(n: i64, d: i64) -> BigRational {
        BigRational::new(BigInt::from(n), BigInt::from(d))
    }

    /// Asserts every pixel against `expected(x, y)` as n/d.
    fn assert_all(c: &Coverage, expected: impl Fn(u32, u32) -> (i64, i64)) {
        for y in 0..c.height() {
            for x in 0..c.width() {
                let (n, d) = expected(x, y);
                assert_eq!(c.exact(x, y), &r(n, d), "pixel ({x}, {y})");
            }
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    fn reversed(p: &[(f64, f64)]) -> Vec<(f64, f64)> {
        p.iter().rev().copied().collect()
    }

    const RULES: [FillRule; 2] = [FillRule::NonZero, FillRule::EvenOdd];

    #[test]
    fn square_on_pixel_grid() {
        let c = exact_area(&[rect(0.0, 0.0, 2.0, 2.0)], FillRule::NonZero, 3, 3).unwrap();
        assert_all(&c, |x, y| if x < 2 && y < 2 { (1, 1) } else { (0, 1) });
    }

    #[test]
    fn square_offset_by_half() {
        let c = exact_area(&[rect(0.5, 0.5, 1.5, 1.5)], FillRule::NonZero, 3, 3).unwrap();
        assert_all(&c, |x, y| if x < 2 && y < 2 { (1, 4) } else { (0, 1) });
    }

    #[test]
    fn right_triangle() {
        let tri = [(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)];
        let c = exact_area(&[tri], FillRule::NonZero, 2, 2).unwrap();
        assert_all(&c, |x, y| match (x, y) {
            (0, 0) => (1, 1),
            (1, 1) => (0, 1),
            _ => (1, 2),
        });
    }

    #[test]
    fn thin_triangle() {
        let tri = [(0.0, 0.0), (3.0, 0.0), (0.0, 1.0)];
        let c = exact_area(&[tri], FillRule::NonZero, 3, 1).unwrap();
        assert_all(&c, |x, _| [(5, 6), (1, 2), (1, 6)][x as usize]);
    }

    #[test]
    fn overlapping_squares_same_orientation() {
        let a = rect(0.0, 0.0, 2.0, 2.0);
        let b = rect(1.0, 1.0, 3.0, 3.0);
        let nz = exact_area(&[a.clone(), b.clone()], FillRule::NonZero, 3, 3).unwrap();
        let eo = exact_area(&[a, b], FillRule::EvenOdd, 3, 3).unwrap();
        assert_eq!(nz.exact(1, 1), &r(1, 1));
        assert_eq!(eo.exact(1, 1), &r(0, 1));
        for c in [&nz, &eo] {
            assert_eq!(c.exact(0, 0), &r(1, 1));
            assert_eq!(c.exact(2, 2), &r(1, 1));
        }
    }

    #[test]
    fn overlapping_squares_opposite_orientation() {
        let a = rect(0.0, 0.0, 2.0, 2.0);
        let b = reversed(&rect(1.0, 1.0, 3.0, 3.0));
        for rule in RULES {
            let c = exact_area(&[a.clone(), b.clone()], rule, 3, 3).unwrap();
            assert_eq!(c.exact(1, 1), &r(0, 1), "{rule:?}");
            assert_eq!(c.exact(0, 0), &r(1, 1), "{rule:?}");
            assert_eq!(c.exact(2, 2), &r(1, 1), "{rule:?}");
        }
    }

    #[test]
    fn bow_tie() {
        let tie = [(0.0, 0.0), (2.0, 2.0), (2.0, 0.0), (0.0, 2.0)];
        for rule in RULES {
            let c = exact_area(&[tie], rule, 2, 2).unwrap();
            assert_all(&c, |_, _| (1, 2));
        }
    }

    #[test]
    fn outside_and_covering() {
        for rule in RULES {
            let out = exact_area(&[rect(10.0, -5.0, 20.0, 3.0)], rule, 4, 3).unwrap();
            assert_all(&out, |_, _| (0, 1));
            let big = rect(-1e6, -1e6, 1e6, 1e6);
            let all = exact_area(&[big], rule, 4, 3).unwrap();
            assert_all(&all, |_, _| (1, 1));
        }
    }

    #[test]
    fn non_finite_is_error() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let poly = [(0.0, 0.0), (1.0, bad), (1.0, 1.0)];
            let err = exact_area(
                &[rect(0.0, 0.0, 1.0, 1.0), poly.to_vec()],
                FillRule::NonZero,
                2,
                2,
            )
            .unwrap_err();
            assert!(matches!(
                err,
                Error::NonFinite {
                    polygon: 1,
                    vertex: 1,
                    ..
                }
            ));
        }
    }

    #[test]
    fn approx_matches_exact() {
        let c = exact_area(
            &[[(0.0, 0.0), (3.0, 0.0), (0.0, 1.0)]],
            FillRule::NonZero,
            3,
            1,
        )
        .unwrap();
        assert_eq!(c.approx(0, 0), 5.0 / 6.0);
        assert_eq!(c.approx(1, 0), 0.5);
    }

    /// Deterministic xorshift64* generator.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        /// Uniform-ish integer in [lo, hi].
        fn range(&mut self, lo: i64, hi: i64) -> i64 {
            lo + (self.next() % (hi - lo + 1) as u64) as i64
        }
    }

    /// Grid step for random vertices: 1/16 pixel.
    const STEP: f64 = 1.0 / 16.0;

    /// A random polygon, possibly self-intersecting, with vertices on the
    /// 1/16 grid within [lo, hi]².
    fn random_polygon(rng: &mut Rng, lo: i64, hi: i64) -> Vec<(f64, f64)> {
        let n = rng.range(3, 7);
        (0..n)
            .map(|_| {
                let x = rng.range(lo * 16, hi * 16) as f64 * STEP;
                let y = rng.range(lo * 16, hi * 16) as f64 * STEP;
                (x, y)
            })
            .collect()
    }

    /// Convex hull, counter-clockwise in y-down coordinates, of random grid
    /// points in [0, size]², or `None` if degenerate.
    fn random_convex(rng: &mut Rng, size: i64) -> Option<Vec<(f64, f64)>> {
        let mut pts: Vec<(i64, i64)> = (0..rng.range(3, 10))
            .map(|_| (rng.range(0, size * 16), rng.range(0, size * 16)))
            .collect();
        pts.sort_unstable();
        pts.dedup();
        let cross = |o: (i64, i64), a: (i64, i64), b: (i64, i64)| {
            (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
        };
        // Andrew's monotone chain.
        let mut hull: Vec<(i64, i64)> = Vec::new();
        for pass in 0..2 {
            let start = hull.len();
            let iter: Box<dyn Iterator<Item = &(i64, i64)>> = if pass == 0 {
                Box::new(pts.iter())
            } else {
                Box::new(pts.iter().rev())
            };
            for &p in iter {
                while hull.len() >= start + 2
                    && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0
                {
                    hull.pop();
                }
                hull.push(p);
            }
            hull.pop();
        }
        (hull.len() >= 3).then(|| {
            hull.into_iter()
                .map(|(x, y)| (x as f64 * STEP, y as f64 * STEP))
                .collect()
        })
    }

    fn shoelace(p: &[(f64, f64)]) -> BigRational {
        let mut twice = BigRational::zero();
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            let ax = BigRational::from_float(a.0).unwrap();
            let ay = BigRational::from_float(a.1).unwrap();
            let bx = BigRational::from_float(b.0).unwrap();
            let by = BigRational::from_float(b.1).unwrap();
            twice += ax * by - bx * ay;
        }
        (twice / int(2)).abs()
    }

    #[test]
    fn convex_area_sums_to_shoelace() {
        let mut rng = Rng(0x5EED_0001);
        let mut checked = 0;
        while checked < 40 {
            let Some(p) = random_convex(&mut rng, 4) else {
                continue;
            };
            for rule in RULES {
                let c = exact_area(&[&p], rule, 4, 4).unwrap();
                assert_eq!(c.total(), shoelace(&p), "{p:?} {rule:?}");
                for a in c.areas() {
                    assert!(a >= &BigRational::zero() && a <= &BigRational::one());
                }
            }
            checked += 1;
        }
    }

    #[test]
    fn reversal_changes_nothing() {
        let mut rng = Rng(0x5EED_0002);
        for _ in 0..30 {
            let polys: Vec<_> = (0..rng.range(1, 2))
                .map(|_| random_polygon(&mut rng, -1, 5))
                .collect();
            let rev: Vec<_> = polys.iter().map(|p| reversed(p)).collect();
            for rule in RULES {
                assert_eq!(
                    exact_area(&polys, rule, 4, 4).unwrap(),
                    exact_area(&rev, rule, 4, 4).unwrap(),
                    "{polys:?} {rule:?}"
                );
            }
        }
    }

    #[test]
    fn whole_pixel_translation_translates_output() {
        let mut rng = Rng(0x5EED_0003);
        for _ in 0..30 {
            let p = random_polygon(&mut rng, 0, 4);
            let (dx, dy) = (rng.range(0, 3), rng.range(0, 3));
            let moved: Vec<_> = p
                .iter()
                .map(|&(x, y)| (x + dx as f64, y + dy as f64))
                .collect();
            for rule in RULES {
                let a = exact_area(&[&p], rule, 8, 8).unwrap();
                let b = exact_area(&[&moved], rule, 8, 8).unwrap();
                for y in 0..8u32 {
                    for x in 0..8u32 {
                        let expected = match (x.checked_sub(dx as u32), y.checked_sub(dy as u32)) {
                            (Some(sx), Some(sy)) => a.exact(sx, sy).clone(),
                            _ => BigRational::zero(),
                        };
                        assert_eq!(b.exact(x, y), &expected, "{p:?} by ({dx}, {dy})");
                    }
                }
            }
        }
    }

    #[test]
    fn enclosing_rectangle_complements_even_odd() {
        let mut rng = Rng(0x5EED_0004);
        for _ in 0..30 {
            let p = random_polygon(&mut rng, -1, 5);
            let r = rect(-2.0, -2.0, 6.0, 6.0);
            let alone = exact_area(&[&p], FillRule::EvenOdd, 4, 4).unwrap();
            let with_r = exact_area(&[&r, &p], FillRule::EvenOdd, 4, 4).unwrap();
            for (a, b) in alone.areas().iter().zip(with_r.areas()) {
                assert_eq!(b, &(BigRational::one() - a), "{p:?}");
            }
        }
    }
}
