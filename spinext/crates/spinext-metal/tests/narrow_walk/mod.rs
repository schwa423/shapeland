// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Helpers shared by step n2's tests of the narrow walk
//! (`model_narrow_walk.rs`, `gpu_narrow_walk.rs`): segments on both sides
//! of the condition under which `walk()` may run in 32 bits, fills made of
//! them, the condition as the audit states it, and a walk of an item in
//! checked 32-bit arithmetic.
//!
//! The condition (`stated_condition`): every coordinate at most 2^20 in
//! magnitude (R7) and |dx|·|dy| < 2^31. Under it the walk's quantities
//! fit a signed 32-bit integer when a cell's start is computed as
//! q = v0 + ⌊s·dv·(U − u0) / d⌋ rather than from R24's full numerator
//! (`narrow_item_points`, which returns `None` at the first overflow).

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use std::collections::BTreeSet;

use spinext_core::layout::{ITEM_CELLS, Segment as LayoutSegment};
use spinext_core::{FillRule, PreparedFill, Segment};
use spinext_testkit::rng::Rng;

/// Subpixels per pixel (R2).
pub const S: i32 = 32;

/// R7's largest prepared vertex coordinate.
pub const M: i32 = 1 << 20;

/// The spans (|dx|, |dy|) of the families, in subpixels: short, long,
/// steep, shallow, vertical and horizontal, and pairs on both sides of
/// |dx|·|dy| = 2^31 (46340² < 2^31 < 46341², 2^16·2^15 = 2^31,
/// 2^21·2^10 = 2^31).
pub const SPANS: [(i32, i32); 30] = [
    // Vertical and horizontal.
    (0, 33),
    (0, 1 << 21),
    (40_000, 0),
    (1 << 21, 0),
    // Short.
    (5, 7),
    (31, 1),
    (1, 31),
    (64, 64),
    // Long, steep and shallow, inside.
    (1, 1 << 21),
    (1 << 21, 1),
    (1 << 21, 1023),
    (1023, 1 << 21),
    (40_960, 25_600),
    // At 2^31: inside.
    (46_340, 46_341),
    (46_341, 46_340),
    (65_535, 32_768),
    (32_768, 65_535),
    (65_536, 32_767),
    (32_767, 65_536),
    // At 2^31: outside.
    (46_341, 46_341),
    (46_342, 46_341),
    (65_536, 32_768),
    (32_768, 65_536),
    (1 << 21, 1024),
    (1024, 1 << 21),
    // Far outside.
    (65_536, 65_536),
    (65_535, 65_537),
    (1 << 20, 3 << 14),
    (1 << 21, 1 << 21),
    ((1 << 21) - 7, (1 << 21) - 13),
];

/// Where a family's segment lies on one axis.
#[derive(Clone, Copy, Debug)]
enum Base {
    /// Across 0, its middle a few subpixels off the origin.
    Origin,
    /// Touching −2^20.
    Low,
    /// Touching 2^20.
    High,
}

/// The end coordinates on one axis of a span `mag` in direction `sign`
/// at `base`, both within R7, or `None`.
fn axis(base: Base, mag: i32, sign: i32, off: i32) -> Option<(i32, i32)> {
    let (a0, a1) = match base {
        Base::Origin => {
            let a0 = -sign * (mag / 2) + off;
            (a0, a0 + sign * mag)
        }
        Base::Low if sign > 0 => (-M, -M + mag),
        Base::Low => (-M + mag, -M),
        Base::High if sign > 0 => (M - mag, M),
        Base::High => (M, M - mag),
    };
    let ok = |v: i32| v.unsigned_abs() <= M as u32;
    (ok(a0) && ok(a1)).then_some((a0, a1))
}

/// The bases of a family: the same on both axes, and mixed.
const BASES: [(Base, Base); 5] = [
    (Base::Origin, Base::Origin),
    (Base::Low, Base::Low),
    (Base::High, Base::High),
    (Base::Low, Base::High),
    (Base::High, Base::Low),
];

/// The distinct segments of span (`adx`, `ady`): each sign of dx and dy
/// at each base where both ends lie within R7.
pub fn span_segments(adx: i32, ady: i32) -> Vec<Segment> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
        for (bx, by) in BASES {
            let (Some((x0, x1)), Some((y0, y1))) = (axis(bx, adx, sx, 7), axis(by, ady, sy, -13))
            else {
                continue;
            };
            if seen.insert((x0, y0, x1, y1)) {
                out.push(Segment::new(x0, y0, x1, y1));
            }
        }
    }
    out
}

/// A segment in the rasterize stage's format.
pub fn layout(s: &Segment) -> LayoutSegment {
    LayoutSegment {
        x0: s.x0,
        y0: s.y0,
        x1: s.x1,
        y1: s.y1,
    }
}

/// The condition the audit states, in 64 bits.
pub fn stated_condition(s: &LayoutSegment) -> bool {
    let in_range = |v: i32| v.unsigned_abs() <= M as u32;
    let dx = (i64::from(s.x1) - i64::from(s.x0)).abs();
    let dy = (i64::from(s.y1) - i64::from(s.y0)).abs();
    [s.x0, s.y0, s.x1, s.y1].into_iter().all(in_range) && dx * dy < 1 << 31
}

/// The segments of the boundary table, with the condition's value:
/// spans at 2^31 at the origin and at R7's ends, coordinates at 2^20 and
/// one past (which only the renderer's hooks could pass to a kernel,
/// never a prepared fill).
pub fn boundary_table() -> Vec<(&'static str, LayoutSegment, bool)> {
    let seg = |x0, y0, x1, y1| LayoutSegment { x0, y0, x1, y1 };
    vec![
        ("46340 × 46341", seg(0, 0, 46_340, 46_341), true),
        ("46341 × 46340, reversed", seg(46_341, 46_340, 0, 0), true),
        ("46341 × 46341", seg(0, 0, 46_341, 46_341), false),
        ("2^16 × (2^15 − 1)", seg(0, 0, 1 << 16, (1 << 15) - 1), true),
        ("(2^16 − 1) × 2^15", seg(0, 0, (1 << 16) - 1, 1 << 15), true),
        ("2^16 × 2^15", seg(0, 0, 1 << 16, 1 << 15), false),
        (
            "2^15 × 2^16, down-left",
            seg(0, 0, -(1 << 15), -(1 << 16)),
            false,
        ),
        ("2^21 × 1023", seg(-M, -M, M, -M + 1023), true),
        ("2^21 × 1024", seg(-M, -M, M, -M + 1024), false),
        ("1023 × 2^21", seg(M, M, M - 1023, -M), true),
        ("1024 × 2^21", seg(M, M, M - 1024, -M), false),
        ("2^21 × 2^21", seg(-M, -M, M, M), false),
        ("vertical 2^21", seg(M, -M, M, M), true),
        ("horizontal 2^21", seg(-M, M, M, M), true),
        ("2^21 × 1", seg(-M, 0, M, 1), true),
        ("short at (2^20, 2^20)", seg(M - 45, M - 77, M, M), true),
        (
            "short at (−2^20, −2^20)",
            seg(-M, -M, -M + 45, -M + 77),
            true,
        ),
        ("x0 at 2^20 + 1", seg(M + 1, 0, M - 40, 70), false),
        ("y1 at −2^20 − 1", seg(0, 0, 50, -M - 1), false),
        ("x1 at 2^30", seg(1 << 30, 0, (1 << 30) + 3, 90), false),
        (
            "near i32::MAX",
            seg(i32::MAX - 100, i32::MAX - 100, i32::MAX - 3, i32::MAX - 7),
            false,
        ),
        (
            "near i32::MIN",
            seg(i32::MIN + 100, i32::MIN + 1, i32::MIN + 3, i32::MIN + 70),
            false,
        ),
    ]
}

/// Seeded segments with |dx|·|dy| just below, at and just above 2^31, at
/// random places within R7, and long ones of random slope.
pub fn seeded_segments(seed: u64, count: usize) -> Vec<LayoutSegment> {
    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let adx = rng.range(1024, 1 << 21);
        let limit = ((1i64 << 31) - 1) / adx;
        let ady = match out.len() % 4 {
            0 => limit - rng.range(0, 2),
            1 => limit + rng.range(1, 3),
            2 => rng.range(1, 1 << 21),
            _ => limit,
        };
        if ady > 1 << 21 {
            continue;
        }
        let (adx, ady) = (adx as i32, ady as i32);
        let place = |rng: &mut Rng, mag: i32| {
            let a0 = rng.range(i64::from(-M), i64::from(M - mag)) as i32;
            (a0, a0 + mag)
        };
        let (mut x0, mut x1) = place(&mut rng, adx);
        let (mut y0, mut y1) = place(&mut rng, ady);
        if rng.below(2) == 0 {
            (x0, x1) = (x1, x0);
        }
        if rng.below(2) == 0 {
            (y0, y1) = (y1, y0);
        }
        out.push(LayoutSegment { x0, y0, x1, y1 });
    }
    out
}

/// A fill of `segments` under NonZero.
pub fn fill(segments: Vec<Segment>) -> PreparedFill {
    PreparedFill {
        segments,
        rule: FillRule::NonZero,
    }
}

/// The triangle (x0, y0), (x1, y1), (x0, y1): `s`, then a horizontal and
/// a vertical edge.
pub fn triangle(s: &Segment) -> Vec<Segment> {
    vec![
        *s,
        Segment::new(s.x1, s.y1, s.x0, s.y1),
        Segment::new(s.x0, s.y1, s.x0, s.y0),
    ]
}

/// The fills of step n2's tests, by name:
/// - each segment of every span alone (an open fill);
/// - the triangle of each span's first sloped segment, which mixes the
///   sloped edge with a vertical one (the narrow walk) and a horizontal
///   one (no walk);
/// - every segment of a span in one fill;
/// - every segment of the spans within 2^17 in one fill, inside and
///   outside the condition alike, under EvenOdd.
pub fn family_fills() -> Vec<(String, PreparedFill)> {
    let mut out = Vec::new();
    let mut boundary = Vec::new();
    for (adx, ady) in SPANS {
        let segments = span_segments(adx, ady);
        assert!(!segments.is_empty(), "span {adx} × {ady}: no segment");
        for (k, s) in segments.iter().enumerate() {
            out.push((format!("{adx} × {ady} #{k}"), fill(vec![*s])));
        }
        if adx != 0 && ady != 0 {
            out.push((
                format!("{adx} × {ady} triangle"),
                fill(triangle(&segments[0])),
            ));
        }
        if segments.len() > 1 {
            out.push((format!("{adx} × {ady} all"), fill(segments.clone())));
        }
        if adx < 1 << 17 && ady < 1 << 17 {
            boundary.extend(segments);
        }
    }
    out.push((
        "the boundary spans in one fill".into(),
        PreparedFill {
            segments: boundary,
            rule: FillRule::EvenOdd,
        },
    ));
    out
}

/// The CPU's piece bound of `f`: per segment, the rows plus the columns
/// it crosses plus one, as `raster.rs` sizes a rasterize.
pub fn piece_bound(f: &PreparedFill) -> u64 {
    f.segments
        .iter()
        .map(|s| {
            let lines = |a: i32, b: i32| (i64::from(a) - i64::from(b)).unsigned_abs() / 32 + 1;
            lines(s.x1, s.x0) + lines(s.y1, s.y0) + 1
        })
        .sum()
}

// ------------------------------------------------- the checked narrow walk

fn floor_div(a: i32, b: i32) -> Option<i32> {
    debug_assert!(b > 0);
    a.checked_div_euclid(b)
}

/// R3's rhu(n, d) in 32 bits: ⌊(2n + d) / 2d⌋ after making d positive.
fn rhu(n: i32, d: i32) -> Option<i32> {
    let (n, d) = if d < 0 {
        (n.checked_neg()?, d.checked_neg()?)
    } else {
        (n, d)
    };
    floor_div(n.checked_mul(2)?.checked_add(d)?, d.checked_mul(2)?)
}

/// The grid lines strictly between `from` and `to`, as `grid_lines()`.
#[derive(Clone, Copy)]
struct Lines {
    first: i32,
    step: i32,
    count: u32,
}

fn lines(from: i32, to: i32) -> Option<Lines> {
    if to > from {
        let first = S.checked_mul(floor_div(from, S)?.checked_add(1)?)?;
        let count = if to > first {
            (to.checked_sub(first)?.checked_add(S - 1)?) / S
        } else {
            0
        };
        Some(Lines {
            first,
            step: S,
            count: count as u32,
        })
    } else {
        let first = S.checked_mul(floor_div(from.checked_sub(1)?, S)?)?;
        let count = if first > to {
            (first.checked_sub(to)?.checked_add(S - 1)?) / S
        } else {
            0
        };
        Some(Lines {
            first,
            step: -S,
            count: count as u32,
        })
    }
}

/// R26's fields of the piece (xa, ya) → (xb, yb) in 32 bits.
fn piece(xa: i32, ya: i32, xb: i32, yb: i32) -> Option<(i32, i32, i32, i32)> {
    let px = floor_div(xa.checked_add(xb)?, 2 * S)?;
    let py = floor_div(ya.checked_add(yb)?, 2 * S)?;
    let cover = yb.checked_sub(ya)?;
    let left = S.checked_mul(px)?;
    let la = xa.checked_sub(left)?;
    let lb = xb.checked_sub(left)?;
    let area = cover.checked_mul(la.checked_add(lb)?)?;
    Some((px, py, cover, area))
}

/// The points of the item of `cells` cells from cell `first` of `s`, as
/// `item_points` gives them, computed with every quantity a signed 32-bit
/// integer: the cell's start from q = v0 + ⌊s·dv·(U − u0) / d⌋, the cuts
/// from the anchor as `walk()` takes them, the order of a row and a
/// column cut by the products |Y − y0|·|dx| and |X − x0|·|dy|, and every
/// piece's fields. `None` at the first quantity that does not fit.
///
/// # Panics
///
/// If `s` is horizontal or `first` is not below its cell count.
pub fn narrow_item_points(s: &LayoutSegment, first: u32, cells: u32) -> Option<Vec<(i64, i64)>> {
    let (x0, y0, x1, y1) = (s.x0, s.y0, s.x1, s.y1);
    let dx = x1.checked_sub(x0)?;
    let dy = y1.checked_sub(y0)?;
    assert!(dy != 0, "a horizontal segment has no item");
    let rows = lines(y0, y1)?;
    let cols = lines(x0, x1)?;
    let den_r = dy.checked_abs()?;
    let den_c = dx.checked_abs()?;
    let major_y = den_r >= den_c;
    let major = if major_y { rows } else { cols };
    let total = u64::from(major.count) + 1;
    assert!(u64::from(first) < total, "cell {first} of {total}");
    let end = u64::from(first) + u64::from(cells);
    let last = end >= total;
    let (u0, v0, u1, v1) = if major_y {
        (y0, x0, y1, x1)
    } else {
        (x0, y0, x1, y1)
    };
    let du = u1.checked_sub(u0)?;
    let dv = v1.checked_sub(v0)?;
    let d = du.checked_abs()?;
    let sign = du.signum();
    let (anchor, q, r, start, mut a, mut b) = if first == 0 {
        (u0, v0, 0, (x0, y0), 0u32, 0u32)
    } else {
        let u = major
            .first
            .checked_add(i32::try_from(first - 1).ok()?.checked_mul(major.step)?)?;
        let t = sign.checked_mul(dv)?.checked_mul(u.checked_sub(u0)?)?;
        let qq = floor_div(t, d)?;
        let r = t.checked_sub(qq.checked_mul(d)?)?;
        let q = v0.checked_add(qq)?;
        let v = q.checked_add(i32::from(r.checked_mul(2)? >= d))?;
        let minor = match dv.signum() {
            1 => floor_div(q, S)?.checked_sub(floor_div(v0, S)?)?,
            -1 => {
                let ceil_n = q.checked_add(i32::from(r != 0))?;
                floor_div(v0.checked_add(S - 1)?, S)?
                    .checked_sub(floor_div(ceil_n.checked_add(S - 1)?, S)?)?
            }
            _ => 0,
        };
        let minor = u32::try_from(minor).ok()?;
        if major_y {
            (u, q, r, (v, u), first, minor)
        } else {
            (u, q, r, (u, v), minor, first)
        }
    };
    let major_cut = |line: i32| -> Option<i32> {
        let n = r.checked_add(
            sign.checked_mul(dv)?
                .checked_mul(line.checked_sub(anchor)?)?,
        )?;
        q.checked_add(rhu(n, d)?)
    };
    let minor_cut = |line: i32| -> Option<i32> {
        let n = du
            .checked_mul(line.checked_sub(q)?)?
            .checked_sub(sign.checked_mul(r)?)?;
        anchor.checked_add(rhu(n, dv)?)
    };
    let mut out = vec![start];
    for _ in 0..2 * cells {
        let at_major = if major_y { a } else { b };
        if (!last && u64::from(at_major) >= end) || (a >= rows.count && b >= cols.count) {
            break;
        }
        let yy = rows
            .first
            .checked_add(i32::try_from(a).ok()?.checked_mul(rows.step)?)?;
        let xx = cols
            .first
            .checked_add(i32::try_from(b).ok()?.checked_mul(cols.step)?)?;
        let order = if b >= cols.count {
            -1
        } else if a >= rows.count {
            1
        } else {
            let row_t = yy.checked_sub(y0)?.checked_abs()?.checked_mul(den_c)?;
            let col_t = xx.checked_sub(x0)?.checked_abs()?.checked_mul(den_r)?;
            row_t.cmp(&col_t) as i32
        };
        let p = match order {
            -1 => {
                let x = if major_y {
                    major_cut(yy)?
                } else {
                    minor_cut(yy)?
                };
                a += 1;
                (x, yy)
            }
            1 => {
                let y = if major_y {
                    minor_cut(xx)?
                } else {
                    major_cut(xx)?
                };
                b += 1;
                (xx, y)
            }
            _ => {
                a += 1;
                b += 1;
                (xx, yy)
            }
        };
        out.push(p);
    }
    if last {
        out.push((x1, y1));
    }
    for w in out.windows(2) {
        piece(w[0].0, w[0].1, w[1].0, w[1].1)?;
    }
    Some(
        out.into_iter()
            .map(|(x, y)| (i64::from(x), i64::from(y)))
            .collect(),
    )
}

/// The first cells of `s`'s items, as `segment_items` gives them.
pub fn item_firsts(cells: u32) -> impl Iterator<Item = u32> {
    (0..cells).step_by(ITEM_CELLS as usize)
}
