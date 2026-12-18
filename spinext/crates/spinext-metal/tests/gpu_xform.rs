// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Experiment x12a (design/012, "The experiment before the build", part
//! (a)): the integer transform kernel `xform_int` (`xform.metal`) against
//! the CPU function of `xform_hooks.rs` and against an independent
//! reference of the rule written here from design/012's text ("Stored
//! points", "The transform (exact, integers)", "The overflow argument",
//! "Error budget").
//!
//! The reference ([`ref_check`], [`ref_point`]) is in 128-bit integers:
//! the per-fill check picks the first k from 39 down to 35 for which every
//! condition holds, and each vertex is floor((S + 2^(k-1)) / 2^k) by
//! Euclidean division of the exact S. It never calls `transform_point`.
//!
//! Stored points are made as design/012's "Flattening at a level" says
//! ([`store`]): R19's points on the untransformed control points with
//! n = max(1, ceil(sqrt((m s) K))), K = 1/(4 tau) or 3/(4 tau), tau =
//! 15/256 px; the box over every control point; o, h, e and q = rnd((P -
//! o) 2^-e) by R20's rounding. The hook has no flattening of its own (its
//! data is seeded), so this file's is the only one; the paths are the
//! corpus's SVG files through the testkit's loader (when the corpus is
//! present, required with `SPINEXT_REQUIRE_CORPUS=1`) and the testkit's
//! multi-app scenes at the three granularities. A fill's level s is the
//! smallest power of two at least ||M||_F.
//!
//! Every fill is checked by the reference and by `fill_check` (same k, A
//! and C, or both refuse) and every point three ways: the reference,
//! `transform_point`, and the GPU kernel (dispatches of up to 2^21 points,
//! each compared whole). Each point's unrounded vertex S / 2^(k+5) is
//! compared with the exact real transform of its unrounded point P (in
//! double-double), against the budget of design/012 ("Error budget") with
//! ||M||_F for ||M||_2.
//!
//! GPU cases run as cases of the GPU harness (`harness`, described in
//! `gpu.rs`): in a child process under API and shader validation, killed
//! at its timeout, only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and
//! otherwise printing a skip line and passing.
//!
//! Mutations checked (each applied alone, then restored):
//! - `xform_int` without the tie term (`sx >> k`): fails `gpu_by_hand`.
//! - `transform_point` shifting by k + 1: fails `the_rule_by_hand`.
//! - `int_table` packing A10 in A01's word and A01 in A10's: fails
//!   `gpu_by_hand`.
//! - `xform_int` truncating q_x to 16 bits (`long(short(q.x))`): fails
//!   `gpu_by_hand`.
//! - `fill_check`'s row bound loosened by one bit (2^64): fails
//!   `the_check_by_hand`.

mod harness;

use std::collections::BTreeMap;
use std::env;
use std::time::Duration;

use spinext_core::{Path, PathCommand, Point};
use spinext_metal::xform_hooks::{
    IntFill, PathFigures, Placement, Refused, fill_check, transform_point,
};
use spinext_testkit::conformance::corpus_required;
use spinext_testkit::corpus;
use spinext_testkit::multiapp::{Config, Granularity, MultiApp, TextSource, noto_sans};
use spinext_testkit::rng::Rng;
use spinext_testkit::scene::{from_corpus, map_points};

use harness::{CASE_VAR, run_in_child};

/// The by-hand dispatch.
const SMALL: Duration = Duration::from_secs(60);
/// Every source: about 10^7 points under shader validation.
const LARGE: Duration = Duration::from_secs(300);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// The by-hand tables on the GPU give their literal vertices.
#[test]
fn gpu_by_hand() {
    run_in_child("xform/by_hand", SMALL);
}

/// Every source, three ways, on the GPU.
#[test]
fn gpu_every_source() {
    run_in_child("xform/every_source", LARGE);
}

// ------------------------------------------------------------ the rule

/// 2^j, exactly, for j in the normal range.
fn p2(j: i32) -> f64 {
    assert!((-1022..=1023).contains(&j), "2^{j}");
    f64::from_bits(((1023 + j) as u64) << 52)
}

/// R20's rounding of an f64 to the nearest integer, ties toward +inf: r =
/// floor(v), f = v - r (exact), r + 1 if f >= 1/2 else r. An integer
/// valued f64 (or not finite).
fn rnd(v: f64) -> f64 {
    let r = v.floor();
    let f = v - r;
    if f >= 0.5 { r + 1.0 } else { r }
}

/// An integer valued f64 as i128, when below 2^100 in magnitude.
fn int(v: f64) -> Option<i128> {
    (v.is_finite() && v.abs() < p2(100)).then_some(v as i128)
}

/// The reference's fill: A00, A01, A10, A11, C_x, C_y and k.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RefFill {
    a: [i128; 4],
    c: [i128; 2],
    k: u32,
}

impl RefFill {
    fn same_as(&self, f: &IntFill) -> bool {
        self.k == f.k
            && (0..4).all(|i| self.a[i] == i128::from(f.a[i]))
            && (0..2).all(|i| self.c[i] == i128::from(f.c[i]))
    }
}

/// ||M||_F = sqrt((m00^2 + m01^2) + (m10^2 + m11^2)), as design/012
/// writes it.
fn frobenius(m: [f64; 4]) -> f64 {
    (((m[0] * m[0]) + (m[1] * m[1])) + ((m[2] * m[2]) + (m[3] * m[3]))).sqrt()
}

/// Per row, |m_i0 o_x| + |m_i1 o_y| + |t_i| in f64, left to right.
fn sigma(p: &Placement, fig: &PathFigures) -> [f64; 2] {
    let (m, o, t) = (p.m, fig.o, p.t);
    [
        ((m[0] * o[0]).abs() + (m[1] * o[1]).abs()) + t[0].abs(),
        ((m[2] * o[0]).abs() + (m[3] * o[1]).abs()) + t[1].abs(),
    ]
}

/// The error budget of design/012 in pixels, ||M||_F for ||M||_2 and the
/// larger row's sum for Sigma: ||M|| h 2^-28.5 + 2^(25-k) + 2^-(k+6) +
/// 2^-50 Sigma.
fn budget(p: &Placement, fig: &PathFigures, k: u32) -> f64 {
    let k = k as i32;
    let s = sigma(p, fig);
    frobenius(p.m) * fig.h * (core::f64::consts::SQRT_2 * p2(-29))
        + p2(25 - k)
        + p2(-(k + 6))
        + p2(-50) * s[0].max(s[1])
}

/// The per-fill check of design/012 ("The transform (exact, integers)"),
/// from its text: M, t finite; for k = 39 down to 35 the first k with
/// every A_ij = rnd(m_ij 2^(e+5+k)) below 2^62 in magnitude, C =
/// rnd(x_o 2^(5+k)) with x_o = ((m00 o_x) + (m01 o_y)) + t_x, each row's
/// |A_i0| Q_x + |A_i1| Q_y + |C_i| + 2^(k-1) < 2^63 exactly, each row's
/// Sigma at most 2^36 px and the budget at most 2^-8 px. `None`: refused.
fn ref_check(p: &Placement, fig: &PathFigures) -> Option<RefFill> {
    let (m, t, o) = (p.m, p.t, fig.o);
    if !m.iter().chain(&t).chain(&o).all(|v| v.is_finite()) || !fig.h.is_finite() {
        return None;
    }
    let xo = [
        ((m[0] * o[0]) + (m[1] * o[1])) + t[0],
        ((m[2] * o[0]) + (m[3] * o[1])) + t[1],
    ];
    let q = fig.q_max.map(|v| i128::from(v.abs()));
    let s = sigma(p, fig);
    for k in (35..=39u32).rev() {
        let ki = k as i32;
        let mut a = [0i128; 4];
        let mut ok = true;
        for (ai, &mi) in a.iter_mut().zip(&m) {
            match int(rnd(mi * p2(fig.e + 5 + ki))) {
                Some(v) if v.abs() < 1i128 << 62 => *ai = v,
                _ => ok = false,
            }
        }
        let (Some(cx), Some(cy)) = (int(rnd(xo[0] * p2(5 + ki))), int(rnd(xo[1] * p2(5 + ki))))
        else {
            continue;
        };
        if !ok {
            continue;
        }
        let half = 1i128 << (k - 1);
        let row = |a0: i128, a1: i128, c: i128| a0.abs() * q[0] + a1.abs() * q[1] + c.abs() + half;
        if row(a[0], a[1], cx) >= 1i128 << 63 || row(a[2], a[3], cy) >= 1i128 << 63 {
            continue;
        }
        if s[0] > p2(36) || s[1] > p2(36) {
            continue;
        }
        if budget(p, fig, k) > p2(-8) {
            continue;
        }
        return Some(RefFill { a, c: [cx, cy], k });
    }
    None
}

/// The rule per point, exactly: S = (A_i0 q_x + A_i1 q_y) + C_i and
/// floor((S + 2^(k-1)) / 2^k) by Euclidean division. Panics if any
/// intermediate (each product, each partial sum, S + 2^(k-1)) is not below
/// 2^63 in magnitude. Also returns S.
fn ref_point(f: &RefFill, q: [i32; 2]) -> ([i128; 2], [i128; 2]) {
    let lim = 1i128 << 63;
    let half = 1i128 << (f.k - 1);
    let unit = 1i128 << f.k;
    let (qx, qy) = (i128::from(q[0]), i128::from(q[1]));
    let mut x = [0i128; 2];
    let mut s = [0i128; 2];
    for r in 0..2 {
        let p0 = f.a[2 * r] * qx;
        let p1 = f.a[2 * r + 1] * qy;
        let s01 = p0 + p1;
        let sr = s01 + f.c[r];
        let shifted = sr + half;
        for v in [p0, p1, s01, sr, shifted] {
            assert!(v.abs() < lim, "an intermediate {v} of {f:?} at {q:?}");
        }
        x[r] = shifted.div_euclid(unit);
        s[r] = sr;
    }
    (x, s)
}

/// The reference's vertex as i32.
fn ref_vertex(f: &RefFill, q: [i32; 2]) -> [i32; 2] {
    ref_point(f, q)
        .0
        .map(|v| i32::try_from(v).expect("a vertex within i32"))
}

// --------------------------------------------------------- by-hand cases

fn ifill(a: [i64; 4], c: [i64; 2], k: u32) -> IntFill {
    IntFill { a, c, k }
}

fn as_ref(f: &IntFill) -> RefFill {
    RefFill {
        a: f.a.map(i128::from),
        c: f.c.map(i128::from),
        k: f.k,
    }
}

/// The by-hand tables and points with their literal vertices: a fill at k
/// = 36 with negative sums and a tie (A = (0.75, 0.5; -0.5, 0.25), C =
/// (0, -0.5) in units of 2^36), then at every k exact ties at -2.5 and
/// 2.5 (toward +inf), and one unit either side of them; stored points
/// near 2^29; the largest row sums.
fn by_hand() -> Vec<(IntFill, [i32; 2], [i32; 2])> {
    let u36 = 1i64 << 36;
    let f = ifill(
        [3 * (u36 / 4), u36 / 2, -(u36 / 2), u36 / 4],
        [0, -(u36 / 2)],
        36,
    );
    let mut cases = vec![
        // S = (-3.75, 2.0) units.
        (f, [-5, 0], [-4, 2]),
        // S = (-1.75, 1.25).
        (f, [-3, 1], [-2, 1]),
        // S = (-0.25, -1.5): the y tie goes to -1.
        (f, [1, -2], [0, -1]),
        // S = (-0.75, 0).
        (f, [-1, 0], [-1, 0]),
        // S = (0, -2.25).
        (f, [2, -3], [0, -2]),
    ];
    for k in 35..=39u32 {
        let h = 1i64 << (k - 1);
        // S = (-2.5, 2.5) units, exactly, and with C one unit off.
        cases.push((ifill([h, 0, 0, h], [0, 0], k), [-5, 5], [-2, 3]));
        cases.push((ifill([h, 0, 0, h], [0, 0], k), [-1, 1], [0, 1]));
        cases.push((ifill([h, 0, 0, h], [-1, -1], k), [-5, 5], [-3, 2]));
        cases.push((ifill([h, 0, 0, h], [1, 1], k), [-5, 5], [-2, 3]));
    }
    // Stored coordinates near 2^29 times A = 2^33 at k = 39 (2^-6
    // subpixel per unit): S = (2^62 - 2^33, -2^62 + 3 2^33), vertices
    // floor(2^23 + 0.484375) and floor(-2^23 + 0.546875).
    cases.push((
        ifill([1 << 33, 0, 0, 1 << 33], [0, 0], 39),
        [(1 << 29) - 1, -(1 << 29) + 3],
        [8_388_608, -8_388_608],
    ));
    // The largest row sum that passes, per k (see `largest`): +/- the
    // vertex 2^(63-k) - 1.
    for k in 35..=39u32 {
        let f = largest_fill(k);
        let top = (1i32 << (63 - k)) - 1;
        let q = (1i32 << 29) - 1;
        cases.push((f, [q, 0], [top, 0]));
        let neg = ifill([1, 0, 0, 0], [-f.c[0], 0], k);
        cases.push((neg, [-q, 0], [-top, 0]));
    }
    cases
}

/// The literal integers of the largest row sum that passes at k: A00 =
/// 1, Q_x = 2^29 - 1, C_x = 2^63 - 2^(k-1) - 2^29; the row sum is 2^63 -
/// 1.
fn largest_fill(k: u32) -> IntFill {
    let c = [
        9_223_372_019_138_035_712i64, // 2^63 - 2^34 - 2^29
        9_223_372_001_958_166_528,    // 2^63 - 2^35 - 2^29
        9_223_371_967_598_428_160,    // 2^63 - 2^36 - 2^29
        9_223_371_898_878_951_424,    // 2^63 - 2^37 - 2^29
        9_223_371_761_439_997_952,    // 2^63 - 2^38 - 2^29
    ][(k - 35) as usize];
    ifill([1, 0, 0, 0], [c, 0], k)
}

/// The path figures and placement whose check gives `largest_fill(k)`:
/// o = 0, e = -20, Q = (2^29 - 1, 0), h = Q_x 2^-20, m00 = 2^(15-k), t_x =
/// C_x 2^-(5+k) (exact in f64).
fn largest_placement(k: u32, t_x: f64) -> (Placement, PathFigures) {
    let qx = (1i64 << 29) - 1;
    (
        Placement {
            m: [p2(15 - k as i32), 0.0, 0.0, 0.0],
            t: [t_x, 0.0],
        },
        PathFigures {
            o: [0.0, 0.0],
            e: -20,
            q_max: [qx, 0],
            h: qx as f64 * p2(-20),
        },
    )
}

/// Both checks on one fill: the same result.
fn both(p: &Placement, fig: &PathFigures) -> Option<IntFill> {
    let r = ref_check(p, fig);
    let h = fill_check(p, fig);
    match (&r, &h) {
        (Some(r), Ok(h)) => assert!(r.same_as(h), "reference {r:?}, hook {h:?}"),
        (None, Err(_)) => {}
        _ => panic!("reference {r:?}, hook {h:?} for {p:?} {fig:?}"),
    }
    h.ok()
}

#[test]
fn the_rule_by_hand() {
    for (f, q, want) in by_hand() {
        assert_eq!(
            ref_vertex(&as_ref(&f), q),
            want,
            "reference: {f:?} at {q:?}"
        );
        assert_eq!(transform_point(&f, q), want, "hook: {f:?} at {q:?}");
    }
    // The largest sum's S + 2^(k-1) is i64::MAX at k = 35.
    let f = largest_fill(35);
    let (_, s) = ref_point(&as_ref(&f), [(1 << 29) - 1, 0]);
    assert_eq!(s[0] + (1i128 << 34), i128::from(i64::MAX));
}

#[test]
fn the_check_by_hand() {
    for k in 35..=39u32 {
        let want = largest_fill(k);
        let t_x = want.c[0] as f64 * p2(-(5 + k as i32));
        assert_eq!(rnd(t_x * p2(5 + k as i32)) as i128, i128::from(want.c[0]));
        let (p, fig) = largest_placement(k, t_x);
        assert_eq!(both(&p, &fig), Some(want), "the largest sum at k {k}");
        // One more representable step of t_x (C_x + 2^10): the row sum is
        // 2^63 + 1023, refused at k; at k - 1, A00 = rnd(1/2) = 1 and C_x
        // halves, so it passes there, and at 35 nothing passes.
        let next = f64::from_bits(t_x.to_bits() + 1);
        assert_eq!(next * p2(5 + k as i32) - t_x * p2(5 + k as i32), 1024.0);
        let (p, fig) = largest_placement(k, next);
        let got = both(&p, &fig);
        if k == 35 {
            assert_eq!(got, None, "k 35: a sum of 2^63 + 1023 is refused");
            assert_eq!(fill_check(&p, &fig), Err(Refused::NoShift));
        } else {
            let c = (want.c[0] + 1024) / 2;
            assert_eq!(got, Some(ifill([1, 0, 0, 0], [c, 0], k - 1)), "k {k}");
        }
    }
    // Refused: a shear of 2^7 on a path of half-extent 2^14 (the budget's
    // grid term about 2^-7.5 px at every k); Sigma above 2^36; NaN.
    let fig = PathFigures {
        o: [0.0, 0.0],
        e: -14,
        q_max: [1 << 28, 1 << 28],
        h: p2(14),
    };
    let shear = Placement {
        m: [1.0, 128.0, 0.0, 1.0],
        t: [0.0, 0.0],
    };
    assert_eq!(both(&shear, &fig), None);
    let unsheared = Placement {
        m: [1.0, 0.0, 0.0, 1.0],
        t: [0.25, -0.75],
    };
    let ok = both(&unsheared, &fig).expect("the identity passes");
    assert_eq!(ok.k, 39);
    assert_eq!(ok.a, [1 << 30, 0, 0, 1 << 30]);
    assert_eq!(ok.c, [1 << 42, -(3 << 42)]);
    let far = Placement {
        m: [1.0, 0.0, 0.0, 1.0],
        t: [p2(36) + p2(20), 0.0],
    };
    assert_eq!(both(&far, &fig), None);
    let nan = Placement {
        m: [1.0, f64::NAN, 0.0, 1.0],
        t: [0.0, 0.0],
    };
    assert_eq!(both(&nan, &fig), None);
}

/// R17 alone does not keep k at 37 or above, since it bounds M P without
/// t: a 32 px path under the identity at t = (2^22, 0) meets R17 and gets
/// k = 35. It fails R20's range (its vertices are near 2^27 subpixels),
/// which the full per-fill check also applies.
#[test]
fn r17_alone_allows_k_35() {
    let fig = PathFigures {
        o: [0.0, 0.0],
        e: -24,
        q_max: [1 << 28, 1 << 28],
        h: 16.0,
    };
    let p = Placement {
        m: [1.0, 0.0, 0.0, 1.0],
        t: [p2(22), 0.0],
    };
    let f = both(&p, &fig).expect("passes at k 35");
    assert_eq!(f.k, 35);
    let v = transform_point(&f, [1 << 28, 0]);
    assert_eq!(v, [(1 << 27) + 512, 0]);
    assert!(v[0] > 1 << 20, "outside R20's range");
}

// ---------------------------------------------------------- stored points

/// 1/(4 tau) and 3/(4 tau), tau = 15/256 px.
const K_QUAD: f64 = 64.0 / 15.0;
const K_CUBIC: f64 = 64.0 / 5.0;

/// A path flattened at a level: the unrounded points P, the stored points
/// q, the figures, and the control points (for R17).
struct Stored {
    p: Vec<[f64; 2]>,
    q: Vec<[i32; 2]>,
    fig: PathFigures,
}

fn control_points(path: &Path) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for cmd in &path.commands {
        let pts = match *cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => [Some(p), None, None],
            PathCommand::QuadTo(c, p) => [Some(c), Some(p), None],
            PathCommand::CubicTo(c1, c2, p) => [Some(c1), Some(c2), Some(p)],
            PathCommand::Close => [None, None, None],
        };
        out.extend(pts.into_iter().flatten().map(|p: Point| [p.x, p.y]));
    }
    out
}

/// max(1, ceil(sqrt(v))), `None` above `cap`.
fn count(v: f64, cap: usize) -> Option<usize> {
    let r = v.sqrt().ceil();
    (r.is_finite() && r <= cap as f64).then_some((r as usize).max(1))
}

/// Step 1: the stored vertices at level s, R19's formulas on the
/// untransformed control points; `None` past `cap` points.
fn vertices(path: &Path, s: f64, cap: usize) -> Option<Vec<[f64; 2]>> {
    let mut out = Vec::new();
    let mut cur = [0.0f64; 2];
    for cmd in &path.commands {
        match *cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => {
                cur = [p.x, p.y];
                out.push(cur);
            }
            PathCommand::QuadTo(c, p) => {
                let (x0, y0, x1, y1, x2, y2) = (cur[0], cur[1], c.x, c.y, p.x, p.y);
                let ux = (x0 - (2.0 * x1)) + x2;
                let uy = (y0 - (2.0 * y1)) + y2;
                let m = ((ux * ux) + (uy * uy)).sqrt();
                let n = count((m * s) * K_QUAD, cap)?;
                for i in 1..n {
                    let t = (i as f64) / (n as f64);
                    let mt = 1.0 - t;
                    let (a, b, c) = (mt * mt, (2.0 * mt) * t, t * t);
                    out.push([
                        ((a * x0) + (b * x1)) + (c * x2),
                        ((a * y0) + (b * y1)) + (c * y2),
                    ]);
                }
                cur = [x2, y2];
                out.push(cur);
            }
            PathCommand::CubicTo(c1, c2, p) => {
                let (x0, y0) = (cur[0], cur[1]);
                let (x1, y1, x2, y2, x3, y3) = (c1.x, c1.y, c2.x, c2.y, p.x, p.y);
                let ux = (x0 - (2.0 * x1)) + x2;
                let uy = (y0 - (2.0 * y1)) + y2;
                let vx = (x1 - (2.0 * x2)) + x3;
                let vy = (y1 - (2.0 * y2)) + y3;
                let m = ((ux * ux) + (uy * uy))
                    .sqrt()
                    .max(((vx * vx) + (vy * vy)).sqrt());
                let n = count((m * s) * K_CUBIC, cap)?;
                for i in 1..n {
                    let t = (i as f64) / (n as f64);
                    let mt = 1.0 - t;
                    let a = (mt * mt) * mt;
                    let b = ((3.0 * mt) * mt) * t;
                    let c = ((3.0 * mt) * t) * t;
                    let d = (t * t) * t;
                    out.push([
                        (((a * x0) + (b * x1)) + (c * x2)) + (d * x3),
                        (((a * y0) + (b * y1)) + (c * y2)) + (d * y3),
                    ]);
                }
                cur = [x3, y3];
                out.push(cur);
            }
            PathCommand::Close => {}
        }
        if out.len() > cap {
            return None;
        }
    }
    Some(out)
}

/// Steps 1 to 7 of design/012's "Flattening at a level". `None` for a
/// path with no point, or past `cap` points.
fn store(path: &Path, cps: &[[f64; 2]], s: f64, cap: usize) -> Option<Stored> {
    if cps.is_empty() {
        return None;
    }
    let mut lo = cps[0];
    let mut hi = cps[0];
    for p in cps {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let o = [(lo[0] * 0.5) + (hi[0] * 0.5), (lo[1] * 0.5) + (hi[1] * 0.5)];
    let h = (hi[0] - o[0])
        .max(o[0] - lo[0])
        .max(hi[1] - o[1])
        .max(o[1] - lo[1]);
    let e = if h == 0.0 {
        0
    } else {
        let b = ((h.to_bits() >> 52) & 0x7ff) as i32;
        assert!(b > 0, "a subnormal half-extent");
        let big_e = b - 1022;
        assert!(p2(big_e - 1) <= h && h < p2(big_e));
        big_e - 29
    };
    let g = p2(e);
    if h > 0.0 {
        assert!(h * p2(-29) < g && g <= h * p2(-28), "step 5's g");
    }
    let p = vertices(path, s, cap)?;
    let scale = p2(-e);
    let mut q = Vec::with_capacity(p.len());
    let mut q_max = [0i64; 2];
    for v in &p {
        let mut w = [0i32; 2];
        for i in 0..2 {
            let d = (v[i] - o[i]) * scale;
            let r = rnd(d);
            assert!((r - d).abs() <= 0.5);
            assert!(r.abs() <= p2(29) + 1.0, "a stored coordinate {r}");
            w[i] = r as i32;
            q_max[i] = q_max[i].max(i64::from(w[i]).abs());
        }
        q.push(w);
    }
    Some(Stored {
        p,
        q,
        fig: PathFigures { o, e, q_max, h },
    })
}

// ------------------------------------------------------------ the sweep

/// The kinds of placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A similarity (rotation, maybe a reflection, scale), arbitrary t.
    Similarity,
    /// A rotation by an awkward angle, t in 1/32 px.
    Rotation,
    /// A non-uniform scale, t in 1/32 px.
    Scale,
    /// A shear of 2^-2 to 2^7 at an ordinary size.
    Shear,
    /// A shear making |m| h about 2^19 to 2^22 px: the refusal limit.
    ShearLimit,
    /// A similarity whose control points reach R17's 2^15 px.
    NearR17,
    /// A similarity moved 2^21 to 2^23 px out (beyond R20's range).
    Far,
    /// A thin diagonal copy of the path stretched across, row sum about
    /// 2^20.5 px (k = 37) within R17.
    Thin37,
    /// The same at about 2^19.6 px (k = 38).
    Thin38,
}

/// One fill of a batch.
struct FillCase {
    kind: Kind,
    source: usize,
    placement: Placement,
    figures: PathFigures,
    reference: RefFill,
    int: IntFill,
    /// R17 holds for every control point.
    r17: bool,
    budget: f64,
}

#[derive(Default)]
struct Batch {
    fills: Vec<FillCase>,
    q: Vec<[i32; 2]>,
    p: Vec<[f64; 2]>,
    fill_of: Vec<u32>,
}

/// Points per dispatch, at most.
const BATCH: usize = 1 << 21;

/// What a sweep saw.
#[derive(Default)]
struct Tally {
    /// Per source: name, files (or scenes), paths, fills, points.
    sources: Vec<(String, usize, usize, usize, usize)>,
    /// Per k (35..39): fills, points, fills within R17 and R20's range.
    per_k: [(usize, usize, usize); 5],
    /// Per (kind, k): fills.
    kinds: BTreeMap<(Kind, u32), usize>,
    /// Per kind: refused fills, skipped (too many points).
    refused: BTreeMap<Kind, usize>,
    skipped: usize,
    points: usize,
    dispatches: usize,
    /// The largest distance of an unrounded vertex from the exact
    /// transform, px, and its ratio to its fill's budget.
    max_err: f64,
    max_ratio: f64,
    /// The largest |X - 32 (M P + t)| per coordinate, subpixels.
    max_rounded: f64,
    /// The smallest k of a fill within R17 and R20's range.
    within_min_k: u32,
}

/// Exact sums and products as double-doubles.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    (p, a.mul_add(b, -p))
}

/// (m_i0 P_x + m_i1 P_y) + t_i as a double-double (hi, lo).
fn exact_row(m0: f64, m1: f64, t: f64, p: [f64; 2]) -> (f64, f64) {
    let (h0, l0) = two_prod(m0, p[0]);
    let (h1, l1) = two_prod(m1, p[1]);
    let (s, e) = two_sum(h0, h1);
    let (s2, e2) = two_sum(s, t);
    let (hi, lo) = two_sum(s2, ((l0 + l1) + e) + e2);
    (hi, lo)
}

/// An i128 as a double-double times 2^j.
fn dd_of(v: i128, j: i32) -> (f64, f64) {
    let hi = v as f64;
    let lo = (v - hi as i128) as f64;
    (hi * p2(j), lo * p2(j))
}

fn dd_sub(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0) + (a.1 - b.1)
}

/// Checks a batch three ways (the GPU's output, when given), records the
/// errors, and empties it.
fn check_batch(batch: &mut Batch, gpu: Option<&[[i32; 2]]>, tally: &mut Tally) {
    let n = batch.q.len();
    if n == 0 {
        return;
    }
    if let Some(g) = gpu {
        assert_eq!(g.len(), n, "the GPU's output length");
    }
    let mut within = vec![true; batch.fills.len()];
    let mut first_diff = None;
    let mut differ = 0usize;
    for i in 0..n {
        let j = batch.fill_of[i] as usize;
        let f = &batch.fills[j];
        let q = batch.q[i];
        let (x, s) = ref_point(&f.reference, q);
        let want = x.map(|v| i32::try_from(v).expect("a vertex within i32"));
        let hook = transform_point(&f.int, q);
        let gpu_v = gpu.map(|g| g[i]);
        if hook != want || gpu_v.is_some_and(|g| g != want) {
            differ += 1;
            first_diff.get_or_insert((i, j, q, want, hook, gpu_v));
        }
        if want.iter().any(|v| v.abs() > 1 << 20) {
            within[j] = false;
        }
        // The error of the unrounded vertex and of the rounded one.
        let k = f.reference.k as i32;
        let m = f.placement.m;
        let t = f.placement.t;
        let p = batch.p[i];
        let ex = [
            exact_row(m[0], m[1], t[0], p),
            exact_row(m[2], m[3], t[1], p),
        ];
        let d = [
            dd_sub(dd_of(s[0], -(k + 5)), ex[0]),
            dd_sub(dd_of(s[1], -(k + 5)), ex[1]),
        ];
        let err = d[0].hypot(d[1]);
        let ratio = err / f.budget;
        assert!(
            err <= f.budget * (1.0 + 1e-9) + 1e-12,
            "point {i} of fill {j} ({:?}, k {k}): unrounded vertex {err} px from the exact \
             transform, above the budget {}",
            f.kind,
            f.budget
        );
        for r in 0..2 {
            let rounded = dd_sub(dd_of(x[r], 0), (ex[r].0 * 32.0, ex[r].1 * 32.0)).abs();
            assert!(
                rounded <= 0.5 + 32.0 * f.budget + 1e-9,
                "point {i}: {rounded}"
            );
            tally.max_rounded = tally.max_rounded.max(rounded);
        }
        tally.max_err = tally.max_err.max(err);
        tally.max_ratio = tally.max_ratio.max(ratio);
    }
    if let Some((i, j, q, want, hook, g)) = first_diff {
        let f = &batch.fills[j];
        panic!(
            "{differ} of {n} points differ; first point {i} of fill {j} ({:?}, {:?}, {:?}, {:?}) \
             q {q:?}: reference {want:?}, hook {hook:?}, GPU {g:?}",
            f.kind, f.placement, f.figures, f.int
        );
    }
    for (j, f) in batch.fills.iter().enumerate() {
        let k = f.reference.k;
        let pts = batch.fill_of.iter().filter(|&&v| v as usize == j).count();
        let slot = &mut tally.per_k[(k - 35) as usize];
        slot.0 += 1;
        slot.1 += pts;
        if f.r17 && within[j] {
            slot.2 += 1;
            tally.within_min_k = tally.within_min_k.min(k);
        }
        *tally.kinds.entry((f.kind, k)).or_default() += 1;
        tally.sources[f.source].3 += 1;
        tally.sources[f.source].4 += pts;
    }
    tally.points += n;
    tally.dispatches += usize::from(gpu.is_some());
    *batch = Batch::default();
}

/// The paths of every source: (name, files or scenes, paths).
fn sources() -> Vec<(String, usize, Vec<Path>)> {
    let mut out = Vec::new();
    let dir = corpus::corpus_tests_dir();
    if dir.is_dir() {
        let manifest =
            std::fs::read_to_string(corpus::manifest_path()).expect("the corpus manifest");
        let mut files = 0;
        let mut paths = Vec::new();
        for rel in corpus::manifest_entries(&manifest) {
            if let Ok(scene) = corpus::load_svg(&dir.join(rel)) {
                files += 1;
                let desc = from_corpus(&scene);
                paths.extend(desc.fills.values().map(|f| f.path.clone()));
            }
        }
        out.push(("corpus".to_string(), files, paths));
    } else {
        assert!(!corpus_required(), "the corpus is required and absent");
        eprintln!("x12a: corpus absent, skipped");
    }
    let mut texts = vec![("synthetic", TextSource::Synthetic)];
    if let Some(font) = noto_sans().filter(|f| f.is_file()) {
        texts.push(("noto", TextSource::Font(font)));
    }
    for (name, text) in texts {
        let mut paths = Vec::new();
        for g in Granularity::ALL {
            let mut app = MultiApp::new(Config {
                granularity: g,
                text: text.clone(),
                ..Config::default()
            })
            .expect("a multi-app scene");
            paths.extend(app.scene().0.fills.values().map(|f| f.path.clone()));
        }
        out.push((format!("multi-app {name}"), Granularity::ALL.len(), paths));
    }
    out
}

/// The smallest power of two at least `v` (> 0).
fn level(v: f64) -> f64 {
    let mut s = p2(v.log2().ceil().clamp(-60.0, 60.0) as i32);
    while s < v {
        s *= 2.0;
    }
    s
}

fn rotation(theta: f64) -> [f64; 4] {
    let (s, c) = theta.sin_cos();
    [c, -s, s, c]
}

fn mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
    ]
}

fn sign(rng: &mut Rng) -> f64 {
    if rng.next_u64() & 1 == 0 { 1.0 } else { -1.0 }
}

/// An awkward angle.
fn angle(rng: &mut Rng) -> f64 {
    use core::f64::consts::{FRAC_PI_2, PI};
    match rng.below(6) {
        0 => 1.0,
        1 => PI / 7.0,
        2 => 2e-9,
        3 => FRAC_PI_2 - 1e-12,
        4 => 355.0 / 113.0,
        _ => rng.uniform(0.0, core::f64::consts::TAU),
    }
}

/// A translation in 1/32 px.
fn t32(rng: &mut Rng, r: i64) -> f64 {
    rng.range(-32 * r, 32 * r) as f64 / 32.0
}

/// The placement of `kind` for a path of centre `c` and half-extent `hp`
/// (path units) with control points `cps`.
fn placement(kind: Kind, rng: &mut Rng, c: [f64; 2], hp: f64, cps: &[[f64; 2]]) -> Placement {
    let size = |rng: &mut Rng, lo: f64, hi: f64| rng.uniform(lo, hi).exp2() / hp;
    let centred = |m: [f64; 4], at: [f64; 2]| Placement {
        m,
        t: [
            at[0] - ((m[0] * c[0]) + (m[1] * c[1])),
            at[1] - ((m[2] * c[0]) + (m[3] * c[1])),
        ],
    };
    match kind {
        Kind::Similarity => {
            let s = size(rng, 1.0, 9.0);
            let mut m = rotation(rng.uniform(0.0, core::f64::consts::TAU)).map(|v| v * s);
            if rng.next_u64() & 1 == 0 {
                m[1] = -m[1];
                m[3] = -m[3];
            }
            let at = [rng.uniform(-1500.0, 1500.0), rng.uniform(-1500.0, 1500.0)];
            centred(m, at)
        }
        Kind::Rotation => Placement {
            m: rotation(angle(rng)),
            t: [t32(rng, 1000), t32(rng, 1000)],
        },
        Kind::Scale => {
            let s = size(rng, 1.0, 8.0);
            let m = [
                sign(rng) * s * rng.uniform(-2.0, 2.0).exp2(),
                0.0,
                0.0,
                sign(rng) * s * rng.uniform(-2.0, 2.0).exp2(),
            ];
            let mut p = centred(m, [t32(rng, 1000), t32(rng, 1000)]);
            p.t = p.t.map(|v| (v * 32.0).round() / 32.0);
            p
        }
        Kind::Shear | Kind::ShearLimit => {
            let sh = sign(rng) * rng.uniform(-2.0, 7.0).exp2();
            let base = if rng.next_u64() & 1 == 0 {
                [1.0, sh, 0.0, 1.0]
            } else {
                [1.0, 0.0, sh, 1.0]
            };
            let s = if kind == Kind::Shear {
                size(rng, 1.0, 6.0)
            } else {
                size(rng, 19.0, 22.0) / sh.abs()
            };
            let m = mul(rotation(rng.uniform(-0.3, 0.3)), base.map(|v| v * s));
            centred(m, [rng.uniform(-500.0, 500.0), rng.uniform(-500.0, 500.0)])
        }
        Kind::NearR17 => {
            let r = rotation(angle(rng));
            let mx = cps
                .iter()
                .flat_map(|p| {
                    [
                        (r[0] * p[0] + r[1] * p[1]).abs(),
                        (r[2] * p[0] + r[3] * p[1]).abs(),
                    ]
                })
                .fold(0.0f64, f64::max);
            let s = p2(15) * (1.0 - rng.uniform(0.0, 1e-6)) / mx;
            Placement {
                m: r.map(|v| v * s),
                t: [rng.range(-16, 16) as f64 / 32.0, rng.uniform(-0.5, 0.5)],
            }
        }
        Kind::Far => {
            let s = size(rng, 1.0, 8.0);
            let m = rotation(rng.uniform(0.0, 6.0)).map(|v| v * s);
            let x = sign(rng) * rng.uniform(21.05, 22.95).exp2() + rng.uniform(0.0, 1.0);
            centred(m, [x, rng.uniform(-1000.0, 1000.0)])
        }
        Kind::Thin37 | Kind::Thin38 => unreachable!("thin placements are made with their path"),
    }
}

/// A thin diagonal copy of a path (centre `c`, half-extent `hp`): its
/// points mapped to L R(45) diag(eps, 1) (P - c) / hp, and the placement
/// diag(alpha, beta) R(-45) with alpha L (1 + eps) = 2^target and beta L =
/// 2^13, t fractional.
fn thin(path: &Path, c: [f64; 2], hp: f64, target: f64, rng: &mut Rng) -> (Path, Placement) {
    let l = rng.uniform(4.0, 10.0).exp2();
    let eps = p2(-7);
    let r45 = rotation(core::f64::consts::FRAC_PI_4);
    let a = mul(r45, [eps * l / hp, 0.0, 0.0, l / hp]);
    let derived = map_points(path, |p| {
        let (x, y) = (p.x - c[0], p.y - c[1]);
        Point::new(a[0] * x + a[1] * y, a[2] * x + a[3] * y)
    });
    let alpha = target.exp2() / (l * (1.0 + eps));
    let beta = p2(13) / l;
    let m = mul(
        [alpha, 0.0, 0.0, beta],
        rotation(-core::f64::consts::FRAC_PI_4),
    );
    let placement = Placement {
        m,
        t: [t32(rng, 64), rng.uniform(-64.0, 64.0)],
    };
    (derived, placement)
}

/// R17 for every control point under M (R18, no t): |32 x'| <= 2^20.
fn meets_r17(m: [f64; 4], cps: &[[f64; 2]]) -> bool {
    cps.iter().all(|p| {
        let x = (m[0] * p[0]) + (m[1] * p[1]);
        let y = (m[2] * p[0]) + (m[3] * p[1]);
        (32.0 * x).abs() <= p2(20) && (32.0 * y).abs() <= p2(20)
    })
}

/// Every corpus path and every second multi-app path, a thin copy of
/// every 12th: about 10^7 points.
const STEPS: [usize; 2] = [1, 2];
const THIN_EVERY: usize = 12;

/// Points per fill, at most.
const FILL_CAP: usize = 1 << 18;

/// The sweep: every `steps[0]`-th corpus path and `steps[1]`-th multi-app
/// path under every kind of placement (a thin copy of every
/// `thin_every`-th path), batched; `gpu` runs a batch on the GPU.
fn sweep(steps: [usize; 2], thin_every: usize, mut gpu: Option<&mut GpuFn>) -> Tally {
    let mut tally = Tally {
        within_min_k: 40,
        ..Tally::default()
    };
    let mut batch = Batch::default();
    let kinds = [
        Kind::Similarity,
        Kind::Rotation,
        Kind::Scale,
        Kind::Shear,
        Kind::ShearLimit,
        Kind::NearR17,
        Kind::Far,
    ];
    for (si, (name, files, paths)) in sources().into_iter().enumerate() {
        tally.sources.push((name.clone(), files, paths.len(), 0, 0));
        let mut rng = Rng::new(0x12a0_0000 + si as u64);
        let step = if name == "corpus" { steps[0] } else { steps[1] };
        for (pi, path) in paths.iter().enumerate().step_by(step) {
            let cps = control_points(path);
            if cps.is_empty() {
                continue;
            }
            let mut lo = cps[0];
            let mut hi = cps[0];
            for p in &cps {
                for i in 0..2 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            let hp = ((hi[0] - lo[0]).max(hi[1] - lo[1])) / 2.0;
            if hp <= 0.0 {
                continue;
            }
            let mut jobs: Vec<(Kind, Option<Path>, Placement)> = kinds
                .iter()
                .map(|&k| (k, None, placement(k, &mut rng, c, hp, &cps)))
                .collect();
            if pi % thin_every == 0 {
                for (kind, target) in [(Kind::Thin37, 20.5), (Kind::Thin38, 19.6)] {
                    let (d, p) = thin(path, c, hp, target, &mut rng);
                    jobs.push((kind, Some(d), p));
                }
            }
            let mut cache: BTreeMap<u64, Option<Stored>> = BTreeMap::new();
            for (kind, derived, placement) in jobs {
                let s = level(frobenius(placement.m));
                let (stored, own_cps);
                let st = match &derived {
                    Some(d) => {
                        own_cps = control_points(d);
                        stored = store(d, &own_cps, s, FILL_CAP);
                        stored.as_ref()
                    }
                    None => {
                        own_cps = Vec::new();
                        cache
                            .entry(s.to_bits())
                            .or_insert_with(|| store(path, &cps, s, FILL_CAP))
                            .as_ref()
                    }
                };
                let Some(st) = st else {
                    tally.skipped += 1;
                    continue;
                };
                let fcps = if derived.is_some() { &own_cps } else { &cps };
                assert!(frobenius(placement.m) <= s);
                let reference = ref_check(&placement, &st.fig);
                let hook = fill_check(&placement, &st.fig);
                let (reference, int) = match (reference, hook) {
                    (Some(r), Ok(h)) => {
                        assert!(r.same_as(&h), "{kind:?}: reference {r:?}, hook {h:?}");
                        (r, h)
                    }
                    (None, Err(_)) => {
                        *tally.refused.entry(kind).or_default() += 1;
                        continue;
                    }
                    (r, h) => panic!(
                        "{kind:?} {placement:?} {:?}: reference {r:?}, hook {h:?}",
                        st.fig
                    ),
                };
                if batch.q.len() + st.q.len() > BATCH {
                    flush(&mut batch, &mut gpu, &mut tally);
                }
                let j = batch.fills.len() as u32;
                batch.q.extend_from_slice(&st.q);
                batch.p.extend_from_slice(&st.p);
                batch.fill_of.extend(std::iter::repeat_n(j, st.q.len()));
                batch.fills.push(FillCase {
                    kind,
                    source: si,
                    placement,
                    figures: st.fig,
                    reference,
                    int,
                    r17: meets_r17(placement.m, fcps),
                    budget: budget(&placement, &st.fig, reference.k),
                });
            }
        }
    }
    flush(&mut batch, &mut gpu, &mut tally);
    tally
}

type GpuFn = dyn FnMut(&Batch) -> Vec<[i32; 2]>;

fn flush(batch: &mut Batch, gpu: &mut Option<&mut GpuFn>, tally: &mut Tally) {
    if batch.q.is_empty() {
        return;
    }
    let out = gpu.as_mut().map(|g| g(batch));
    check_batch(batch, out.as_deref(), tally);
}

fn report(tally: &Tally) {
    for (name, files, paths, fills, points) in &tally.sources {
        println!(
            "x12a source {name}: {files} files or scenes, {paths} paths, {fills} fills, {points} points"
        );
    }
    for (i, (fills, points, within)) in tally.per_k.iter().enumerate() {
        println!(
            "x12a k {}: {fills} fills, {points} points, {within} fills within R17 and R20's range",
            35 + i
        );
    }
    for ((kind, k), n) in &tally.kinds {
        println!("x12a {kind:?} k {k}: {n} fills");
    }
    println!(
        "x12a refused {:?}; skipped over {FILL_CAP} points: {}",
        tally.refused, tally.skipped
    );
    println!(
        "x12a {} points in {} dispatches; largest unrounded error {:.3e} px ({:.3} of its budget); \
         largest rounded error {:.6} subpixels; smallest k within R17 and R20 {}",
        tally.points,
        tally.dispatches,
        tally.max_err,
        tally.max_ratio,
        tally.max_rounded,
        tally.within_min_k
    );
}

/// The claim that every k from 35 to 39 occurs and that no fill within
/// R17 and R20's range gets k below 37.
fn assert_coverage(tally: &Tally) {
    assert!(
        tally.per_k.iter().all(|s| s.0 > 0),
        "every k: {:?}",
        tally.per_k
    );
    assert!(
        tally.within_min_k >= 37,
        "a fill within R17 and R20 at k {}",
        tally.within_min_k
    );
    assert!(tally.per_k[2].2 > 0, "k 37 within R17 and R20");
}

/// The reference and the hook's CPU function on every source (a sample
/// of the paths in debug).
#[test]
fn reference_equals_hook_on_every_source() {
    let (steps, thin_every) = if cfg!(debug_assertions) {
        ([16, 32], 2)
    } else {
        (STEPS, THIN_EVERY)
    };
    let tally = sweep(steps, thin_every, None);
    report(&tally);
    assert_coverage(&tally);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::xform_hooks::{
        IntFill, Kernel, Placement, SeededFill, XformData, XformKernels, pairs_of,
    };

    use super::harness::{NO_DEVICE, PASSED};
    use super::{Batch, STEPS, THIN_EVERY, assert_coverage, by_hand, report, sweep};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "xform/by_hand" => gpu_by_hand(),
            "xform/every_source" => every_source(),
            other => panic!("GPU case {other}: unknown"),
        });
        println!("{PASSED}: {case}");
    }

    fn seeded_fill(int: IntFill) -> SeededFill {
        SeededFill {
            class: 0,
            placement: Placement {
                m: [0.0; 4],
                t: [0.0; 2],
            },
            figures: spinext_metal::xform_hooks::PathFigures {
                o: [0.0; 2],
                e: 0,
                q_max: [0; 2],
                h: 0.0,
            },
            int,
            float: [0.0; 6],
            float_tol: 0,
        }
    }

    /// The integer kernel on `fills`, points `q` of fills `fill_of`.
    fn run_int(fills: Vec<SeededFill>, q: Vec<[i32; 2]>, fill_of: Vec<u32>) -> Vec<[i32; 2]> {
        let data = XformData {
            qf: q.iter().map(|v| v.map(|c| c as f32)).collect(),
            fills,
            q,
            fill_of,
        };
        let k = XformKernels::new(&data).unwrap_or_else(|e| panic!("{e}"));
        k.run(Kernel::Int).unwrap_or_else(|e| panic!("{e}"));
        pairs_of(&k.output(Kernel::Int))
    }

    fn gpu_by_hand() {
        let cases = by_hand();
        let got = run_int(
            cases.iter().map(|c| seeded_fill(c.0)).collect(),
            cases.iter().map(|c| c.1).collect(),
            (0..cases.len() as u32).collect(),
        );
        for (i, ((f, q, want), g)) in cases.iter().zip(&got).enumerate() {
            assert_eq!(g, want, "by-hand case {i}: {f:?} at {q:?}");
        }
        println!("x12a by hand: {} points equal", cases.len());
    }

    fn every_source() {
        let mut gpu = |b: &Batch| {
            run_int(
                b.fills.iter().map(|f| seeded_fill(f.int)).collect(),
                b.q.clone(),
                b.fill_of.clone(),
            )
        };
        let tally = sweep(STEPS, THIN_EVERY, Some(&mut gpu));
        report(&tally);
        assert_coverage(&tally);
    }
}
