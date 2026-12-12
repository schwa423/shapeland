// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 7: the accuracy bound R36 against the exact-area oracle (R47
//! item 7).

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::Signed;
use spinext_core::limits::SUBPIXELS_PER_PIXEL;
use spinext_core::{Fill, FillRule, Path, Renderer, SurfaceSize, Transform};

use super::geometry::{self, Box2, Seg};
use super::{Check, PrepareFn, Recorder, Report, Rng, observe_coverage, rasterize, release};
use crate::exact_area::{self, exact_area};

/// The polygons' vertices are integers at this many units per pixel.
const SCALE: i64 = 1024;
/// One subpixel (1/32 px) in those units.
const SUBPIXEL: i64 = SCALE / SUBPIXELS_PER_PIXEL as i64;
/// Subpixels per pixel (R2), at the width of prepared [`Seg`]s.
const SUB: i64 = SUBPIXELS_PER_PIXEL as i64;
/// The surface side, in pixels.
const SIDE: u32 = 10;
/// The number of seeded polygons; each is checked under both rules.
const POLYGONS: usize = 24;

/// A seeded polygon with vertices at 1/1024 px inside the surface (with
/// a quarter-pixel margin), consecutive vertices distinct. Even-numbered
/// polygons have every vertex on the 1/32 grid, so n_v = 0 for them.
fn polygon(rng: &mut Rng, on_grid: bool) -> Vec<(i64, i64)> {
    let lo = SCALE / 4;
    let hi = i64::from(SIDE) * SCALE - SCALE / 4;
    let mut verts: Vec<(i64, i64)> = Vec::new();
    let n = rng.range(3, 6) as usize;
    while verts.len() < n {
        let mut v = (rng.range(lo, hi), rng.range(lo, hi));
        if on_grid {
            v = (v.0 - v.0 % SUBPIXEL, v.1 - v.1 % SUBPIXEL);
        }
        if verts.last() != Some(&v) {
            verts.push(v);
        }
    }
    if verts.first() == verts.last() {
        verts.pop();
    }
    verts
}

/// Check 7 (R36). For seeded polygons made of lines, prepared with
/// `prepare` and rendered with `r`: at every pixel where the original
/// polygon's winding number provably takes at most two consecutive values
/// (no original edge meets the pixel's closed square, or exactly one does
/// with neither end point inside it), the coverage is within R36's bound
/// of 255 times the exact covered fraction, with n_c and n_v counted as
/// R36 defines them. Other pixels are skipped.
pub fn check_r36_accuracy(prepare: PrepareFn, r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::R36Accuracy);
    let mut rng = Rng::new(0x5EED_0701);
    let size = SurfaceSize::new(SIDE, SIDE);
    for n in 0..POLYGONS {
        let verts = polygon(&mut rng, n % 2 == 0);
        let mut path = Path::new();
        for (k, &(x, y)) in verts.iter().enumerate() {
            let (x, y) = (x as f64 / SCALE as f64, y as f64 / SCALE as f64);
            if k == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        path.close();
        let points: Vec<(f64, f64)> = verts
            .iter()
            .map(|&(x, y)| (x as f64 / SCALE as f64, y as f64 / SCALE as f64))
            .collect();
        let edges: Vec<Seg> = (0..verts.len())
            .map(|k| {
                let (a, b) = (verts[k], verts[(k + 1) % verts.len()]);
                Seg {
                    x0: a.0,
                    y0: a.1,
                    x1: b.0,
                    y1: b.1,
                }
            })
            .collect();

        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            rec.case();
            let case = format!("seeded polygon {n} {rule:?} {verts:?} (1/1024 px)");
            let fill = Fill {
                path: path.clone(),
                rule,
                transform: Transform::IDENTITY,
            };
            let prepared = match prepare(&fill) {
                Ok(p) => p,
                Err(e) => {
                    rec.fail("R36", &case, "preparation succeeds", format!("error: {e}"));
                    continue;
                }
            };
            let Some(id) = rasterize(&mut rec, r, "R36", &case, &prepared) else {
                continue;
            };
            let cov = observe_coverage(&mut rec, r, &case, id, size, (0, 0));
            release(&mut rec, r, "R36", &case, id);
            let Some(cov) = cov else {
                continue;
            };
            // The oracle keeps its own fill rule type so that it stays
            // independent of `spinext-core`.
            let oracle_rule = match rule {
                FillRule::NonZero => exact_area::FillRule::NonZero,
                FillRule::EvenOdd => exact_area::FillRule::EvenOdd,
            };
            let exact = match exact_area(&[&points], oracle_rule, SIDE, SIDE) {
                Ok(c) => c,
                Err(e) => {
                    rec.fail("R36", &case, "the oracle accepts the polygon", e);
                    continue;
                }
            };
            let prepared_segs: Vec<Seg> = prepared
                .segments
                .iter()
                .map(|&s| s.into())
                .filter(|s: &Seg| s.y0 != s.y1)
                .collect();
            for j in 0..i64::from(SIDE) {
                for i in 0..i64::from(SIDE) {
                    let square = Box2 {
                        x0: i * SCALE,
                        y0: j * SCALE,
                        x1: i * SCALE + SCALE,
                        y1: j * SCALE + SCALE,
                        open: false,
                    };
                    let meeting: Vec<&Seg> = edges
                        .iter()
                        .filter(|e| geometry::meets(**e, square))
                        .collect();
                    let two_values = match meeting.as_slice() {
                        [] => true,
                        [e] => {
                            !geometry::point_in(e.x0, e.y0, square)
                                && !geometry::point_in(e.x1, e.y1, square)
                        }
                        _ => false,
                    };
                    if !two_values {
                        continue;
                    }
                    let n_c = prepared_segs
                        .iter()
                        .filter(|s| {
                            geometry::meets(
                                **s,
                                Box2 {
                                    x0: SUB * i,
                                    y0: SUB * j,
                                    x1: SUB * i + SUB,
                                    y1: SUB * j + SUB,
                                    open: false,
                                },
                            )
                        })
                        .count() as i64;
                    let grown = Box2 {
                        x0: square.x0 - SUBPIXEL,
                        y0: square.y0 - SUBPIXEL,
                        x1: square.x1 + SUBPIXEL,
                        y1: square.y1 + SUBPIXEL,
                        open: false,
                    };
                    let off_grid = |v: i64| v % SUBPIXEL != 0;
                    let n_v = edges
                        .iter()
                        .filter(|e| {
                            (off_grid(e.x0) || off_grid(e.y0) || off_grid(e.x1) || off_grid(e.y1))
                                && geometry::meets(**e, grown)
                        })
                        .count() as i64;
                    // 1/2 + 255·(n_c·129/8192 + n_v·137/4096), over 8192.
                    let bound = BigRational::new(
                        BigInt::from(4096 + 255 * (129 * n_c + 274 * n_v)),
                        BigInt::from(8192),
                    );
                    let got = cov[(j * i64::from(SIDE) + i) as usize];
                    let ideal = exact.exact(i as u32, j as u32) * BigInt::from(255);
                    let error = (BigRational::from_integer(BigInt::from(got)) - &ideal).abs();
                    if error > bound {
                        rec.fail(
                            "R36",
                            format!("{case} pixel ({i}, {j}), n_c {n_c}, n_v {n_v}"),
                            format!(
                                "coverage within {:.3} of {:.3}",
                                ratio(&bound),
                                ratio(&ideal)
                            ),
                            got,
                        );
                    }
                }
            }
        }
    }
    rec.finish()
}

fn ratio(v: &BigRational) -> f64 {
    use num_traits::ToPrimitive;
    v.to_f64().unwrap_or(f64::NAN)
}
