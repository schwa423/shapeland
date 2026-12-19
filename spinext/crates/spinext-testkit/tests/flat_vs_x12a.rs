// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The R19b reference (`flat_reference`) against experiment x12a's
//! independent reference (`spinext-metal/tests/gpu_xform.rs`), on the
//! sources where both apply: the corpus's paths (required with
//! `SPINEXT_REQUIRE_CORPUS=1`) and the multi-app scenes, under x12a's
//! kinds of placement, at x12a's level (the smallest power of two at
//! least ‖M‖_F).
//!
//! Everything between the two `copied` markers is `gpu_xform.rs` at
//! commit 8a90b6e, copied verbatim (the metal crate's test cannot be
//! called from here); only `Placement` and `PathFigures`, which it took
//! from `spinext_metal::xform_hooks`, are redeclared above the copy with
//! the fields it uses.
//!
//! Compared: every stored point and the figures (o, h, e, Q) of each
//! flattened path; for each fill, x12a's per-fill check (k searched from
//! 39 down to 35) against R19b's place: where x12a gives k = 39 and R19b
//! accepts, A, C and every vertex; elsewhere, that R19b refuses whenever
//! x12a refuses or needs k < 39, and that R19b's refusals of x12a's k = 39
//! fills are G3's (x12a has no G3).

#![allow(dead_code, clippy::all)]

use std::collections::BTreeMap;
use std::time::Instant;

use spinext_core::{FillRule, Path, PathCommand, Point};
use spinext_testkit::conformance::corpus_required;
use spinext_testkit::corpus;
use spinext_testkit::flat_reference::{
    PlaceError, Refusal, budget_ratio, flatten_ref, place_ref, vertex_ref,
};
use spinext_testkit::multiapp::{Config, Granularity, MultiApp, TextSource, noto_sans};
use spinext_testkit::rng::Rng;
use spinext_testkit::scene::{from_corpus, map_points};

/// `spinext_metal::xform_hooks::Placement`'s fields.
#[derive(Clone, Copy, Debug)]
struct Placement {
    m: [f64; 4],
    t: [f64; 2],
}

/// `spinext_metal::xform_hooks::PathFigures`'s fields.
#[derive(Clone, Copy, Debug)]
struct PathFigures {
    o: [f64; 2],
    e: i32,
    q_max: [i64; 2],
    h: f64,
}

// ------------------------------------------- copied from gpu_xform.rs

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

// ------------------------------------------------ end of the copy

/// What the comparison saw.
#[derive(Default, Debug)]
struct Seen {
    paths: usize,
    flattened: usize,
    skipped: usize,
    stored_points: usize,
    fills: usize,
    both_accept: usize,
    vertices: usize,
    /// R19b's refusals of fills x12a gives k = 39.
    refused_at_39: BTreeMap<Refusal, usize>,
    /// R19b's outcomes for fills x12a gives k < 39 or refuses.
    refused_else: BTreeMap<String, usize>,
    worst_ratio: f64,
}

fn compare_fill(path: &Path, cps: &[[f64; 2]], placement: Placement, seen: &mut Seen) {
    let s = level(frobenius(placement.m));
    let Some(st) = store(path, cps, s, FILL_CAP) else {
        seen.skipped += 1;
        return;
    };
    let flat = flatten_ref(path, FillRule::NonZero, s).expect("R19b flattens what x12a stores");
    seen.flattened += 1;
    let fig = flat.figures.expect("a box");
    assert_eq!(
        fig.origin.map(f64::to_bits),
        st.fig.o.map(f64::to_bits),
        "o"
    );
    assert_eq!(fig.h.to_bits(), st.fig.h.to_bits(), "h");
    assert_eq!(fig.e, st.fig.e, "e");
    assert_eq!(flat.q_max.map(i64::from), st.fig.q_max, "Q");
    assert_eq!(flat.points, st.q, "stored points");
    assert_eq!(flat.unrounded.len(), st.p.len());
    for (a, b) in flat.unrounded.iter().zip(&st.p) {
        assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits), "unrounded points");
    }
    seen.stored_points += st.q.len();
    seen.fills += 1;
    let x12a = ref_check(&placement, &st.fig);
    let r19b = place_ref(&flat, placement.m, placement.t);
    match (x12a, r19b) {
        (Some(x), Ok(Some(p))) => {
            assert_eq!(x.k, 39, "R19b accepts a fill x12a gives k = {}", x.k);
            assert_eq!((x.a, x.c), (p.a, p.c), "A and C");
            for &q in &flat.points {
                let (want, _) = ref_point(&x, q);
                let (got, _) = vertex_ref(&p, q);
                assert_eq!(want.map(|v| v as i32), got, "vertex of {q:?}");
            }
            seen.both_accept += 1;
            seen.vertices += flat.points.len();
            seen.worst_ratio =
                seen.worst_ratio
                    .max(budget_ratio(&flat, placement.m, placement.t, &p));
        }
        (Some(x), Err(PlaceError::Refused(r))) if x.k == 39 => {
            assert_eq!(
                r,
                Refusal::Range,
                "R19b refuses a k = 39 fill other than by G3"
            );
            *seen.refused_at_39.entry(r).or_default() += 1;
        }
        (Some(x), Err(e)) => {
            *seen
                .refused_else
                .entry(format!("x12a k {} / {e:?}", x.k))
                .or_default() += 1;
        }
        (None, Err(e)) => {
            *seen
                .refused_else
                .entry(format!("x12a refuses / {e:?}"))
                .or_default() += 1;
        }
        (x, r) => panic!("x12a {x:?}, R19b {r:?} for {placement:?}"),
    }
}

/// Every `step`-th path of each source under x12a's placements (a thin
/// copy of every 12th), the same seeds as x12a's sweep.
#[test]
fn reference_agrees_with_x12a() {
    let started = Instant::now();
    let (corpus_step, app_step) = if cfg!(debug_assertions) {
        (32, 64)
    } else {
        (1, 2)
    };
    let mut seen = Seen::default();
    let kinds = [
        Kind::Similarity,
        Kind::Rotation,
        Kind::Scale,
        Kind::Shear,
        Kind::ShearLimit,
        Kind::NearR17,
        Kind::Far,
    ];
    for (si, (name, _, paths)) in sources().into_iter().enumerate() {
        let mut rng = Rng::new(0x12a0_0000 + si as u64);
        let step = if name == "corpus" {
            corpus_step
        } else {
            app_step
        };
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
            seen.paths += 1;
            for &k in &kinds {
                let p = placement(k, &mut rng, c, hp, &cps);
                compare_fill(path, &cps, p, &mut seen);
            }
            if pi % THIN_EVERY == 0 {
                for target in [20.5, 19.6] {
                    let (d, p) = thin(path, c, hp, target, &mut rng);
                    let dcps = control_points(&d);
                    compare_fill(&d, &dcps, p, &mut seen);
                }
            }
        }
    }
    println!("x12a agreement: {seen:?}; {:.1?}", started.elapsed());
    assert!(seen.both_accept > 0 && seen.vertices > 0);
}

/// Every 12th path gets thin copies, as in x12a's sweep.
const THIN_EVERY: usize = 12;

/// Points per fill, at most (x12a's cap).
const FILL_CAP: usize = 1 << 18;
