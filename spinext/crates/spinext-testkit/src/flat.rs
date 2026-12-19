// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second preparation's conformance data and checks (design/016
//! "Conformance", R47 item 1 for R19b): the stored points and figures of
//! each flattened path, each placed fill's integers or its refusal, every
//! vertex, and the prepared fill's segments in order.
//!
//! `fixtures/flatten.json` is written by the independent reference
//! [`crate::flat_reference`] from [`fixture_inputs`]: the by-hand cases
//! of design/016's testing plan ([`by_hand_inputs`]) and seeded generated
//! paths, levels and placements ([`generated_inputs`] with
//! [`FIXTURE_SEED`]), in the file's `cases`; and F6's clamp cases
//! ([`clamp_inputs`]) in its `clamp`, which [`check_flatten_fixtures`]
//! and [`check_place_fixtures`] do not load ([`check_clamp_fixtures`]
//! does). Regenerate it with
//! `SPINEXT_WRITE_FLAT_FIXTURE=1 cargo test --offline -p spinext-testkit
//! --test flat_reference write_flatten_fixture -- --ignored`; the running
//! test `flatten_fixture_is_reproducible` checks that the file equals what
//! the reference writes now. The file is loaded here, never by
//! `fixtures.rs`.
//!
//! In the file every f64 is the 16 hex digits of its bit pattern. A
//! placement's `outcome` is `accepted`, `empty` (the empty path: accepted,
//! no integers, no segments), `non-finite-transform` (G1, an error) or a
//! refusal: `level`, `range`, `origin`, `matrix`, `rows`, `budget` (G2 to
//! G7). Vertices are one per stored point; the segments follow from them
//! and `subpath_ends`.
//!
//! The checks take the implementation's functions as parameters
//! ([`FlatFns`]), so they compile before the implementation exists.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use spinext_core::{
    Error, FillRule, FlatPath, Path, PathCommand, PathGrammarError, Placed, Point, PreparedFill,
    Segment, Transform,
};

use crate::flat_reference::{
    Figures, FlatError, PlaceError, RefFlat, Refusal, budget_ratio, flatten_ref, frobenius, p2,
    place_ref, segments_ref, vertices_ref,
};
use crate::rng::Rng;

const FLATTEN_JSON: &str = include_str!("../fixtures/flatten.json");

/// The seed of the fixture's generated cases.
pub const FIXTURE_SEED: u64 = 0x016f_1a77;
/// How many generated cases the fixture holds.
pub const FIXTURE_GENERATED: usize = 48;

/// An implementation error, classified so that it can be compared with
/// the reference's. The caller's `classify` maps `spinext_core::Error`
/// onto it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    /// F1: R9's grammar.
    Grammar {
        /// The first offending command.
        command: usize,
        /// What is wrong with it.
        error: PathGrammarError,
    },
    /// F1: an invalid level.
    Level,
    /// F1: a non-finite coordinate.
    NonFinitePoint {
        /// Its command.
        command: usize,
    },
    /// F2: R21's error of too many segments, from a curve's r above 2^20
    /// or from more than 2^20 stored segments. "Which count the error of
    /// too many segments carries is not specified; conformance compares
    /// only its kind" (R19b F2), so neither the count nor the curve is
    /// carried.
    TooManySegments,
    /// F5: the half-extent outside 2^−960 ≤ h < 2^960.
    Extent,
    /// G1.
    NonFiniteTransform,
    /// G2 to G7.
    Refused(Refusal),
    /// Anything else: always a failure.
    Other,
}

impl ErrorClass {
    /// The class of a reference flatten error.
    pub fn of_flat(e: FlatError) -> Self {
        match e {
            FlatError::Grammar { command, error } => Self::Grammar { command, error },
            FlatError::Level => Self::Level,
            FlatError::NonFinitePoint { command } => Self::NonFinitePoint { command },
            FlatError::CurveCount { .. } | FlatError::TooManySegments { .. } => {
                Self::TooManySegments
            }
            FlatError::Extent => Self::Extent,
        }
    }

    /// The class of a reference place error.
    pub fn of_place(e: PlaceError) -> Self {
        match e {
            PlaceError::NonFiniteTransform => Self::NonFiniteTransform,
            PlaceError::Refused(r) => Self::Refused(r),
        }
    }
}

/// The implementation under test.
#[derive(Clone, Copy)]
pub struct FlatFns {
    /// R19b F1 to F6.
    pub flatten: fn(&Path, FillRule, f64) -> Result<FlatPath, Error>,
    /// R19b G1 to G7.
    pub place: fn(&FlatPath, Transform, [f64; 2]) -> Result<Placed, Error>,
    /// The vertex rule.
    pub transform_point: fn(&Placed, [i32; 2]) -> [i32; 2],
    /// The prepared fill.
    pub transform_flat: fn(&FlatPath, &Placed) -> PreparedFill,
    /// Maps an implementation error to its class.
    pub classify: fn(&Error) -> ErrorClass,
}

// ------------------------------------------------------------ the inputs

/// A path, a rule, a level and placements to flatten and place.
#[derive(Clone, Debug)]
pub struct FlatInput {
    /// A name.
    pub name: String,
    /// The path.
    pub path: Path,
    /// The fill rule.
    pub rule: FillRule,
    /// The level s.
    pub level: f64,
    /// (M as m00, m01, m10, m11; t).
    pub placements: Vec<([f64; 4], [f64; 2])>,
}

fn path_of(cmds: &[PathCommand]) -> Path {
    Path {
        commands: cmds.to_vec(),
    }
}

fn mv(x: f64, y: f64) -> PathCommand {
    PathCommand::MoveTo(Point::new(x, y))
}
fn ln(x: f64, y: f64) -> PathCommand {
    PathCommand::LineTo(Point::new(x, y))
}
fn quad(cx: f64, cy: f64, x: f64, y: f64) -> PathCommand {
    PathCommand::QuadTo(Point::new(cx, cy), Point::new(x, y))
}
fn cubic(c: [f64; 6]) -> PathCommand {
    PathCommand::CubicTo(
        Point::new(c[0], c[1]),
        Point::new(c[2], c[3]),
        Point::new(c[4], c[5]),
    )
}

/// The next f64 up.
pub fn up(v: f64) -> f64 {
    if v == 0.0 {
        f64::from_bits(1)
    } else if v > 0.0 {
        f64::from_bits(v.to_bits() + 1)
    } else {
        f64::from_bits(v.to_bits() - 1)
    }
}

/// The next f64 down.
pub fn down(v: f64) -> f64 {
    -up(-v)
}

/// Example 9.10's square [0, 2] × [0, 1].
pub fn square_9_10() -> Path {
    path_of(&[
        mv(0.0, 0.0),
        ln(2.0, 0.0),
        ln(2.0, 1.0),
        ln(0.0, 1.0),
        PathCommand::Close,
    ])
}

const ID: [f64; 4] = [1.0, 0.0, 0.0, 1.0];

/// The quadratic (0, 0), (0, 0), (m, 0) (R19's m is m) or the cubic
/// (0, 0), (0, 0), (0, 0), (m, 0) (m again).
fn one_curve(m: f64, cubic_: bool) -> Path {
    if cubic_ {
        path_of(&[mv(0.0, 0.0), cubic([0.0, 0.0, 0.0, 0.0, m, 0.0])])
    } else {
        path_of(&[mv(0.0, 0.0), quad(0.0, 0.0, m, 0.0)])
    }
}

/// F2's n with constant `k` for R19's m = `m` at level 1.
fn n_with(m: f64, k: f64) -> f64 {
    ((m * 1.0) * k).sqrt().ceil().max(1.0)
}

/// An m (level 1) for which F2's n with `k` differs from n with `other`
/// (K's bit pattern decides n), with n at most `cap`.
pub fn k_decides_n(k: f64, other: f64, cap: u32) -> f64 {
    for n in 2..=cap {
        let target = f64::from(n * n) / k;
        let mut m = target;
        for _ in 0..64 {
            m = down(m);
        }
        for _ in 0..128 {
            if n_with(m, k) != n_with(m, other) {
                return m;
            }
            m = up(m);
        }
    }
    panic!("no m below n = {cap} where K's last bit decides n");
}

/// The level s at which the quadratic (0, 0), (0, 0), (1, 0) has r =
/// 2^20 exactly (the largest such s), and the next f64 above it, whose r
/// is above 2^20.
pub fn r_boundary_levels() -> (f64, f64) {
    let k2 = crate::flat_reference::K2;
    let mut s = p2(40) / k2;
    for _ in 0..64 {
        s = down(s);
    }
    for _ in 0..256 {
        let r = ((1.0 * s) * k2).sqrt();
        let r_up = ((1.0 * up(s)) * k2).sqrt();
        if r <= p2(20) && r_up > p2(20) {
            assert_eq!(r, p2(20), "r at the boundary is 2^20 itself");
            return (s, up(s));
        }
        s = up(s);
    }
    panic!("no boundary level found");
}

/// The thin path of the G7 boundary: [−1, 1] × [−2^−6, 2^−6], and the
/// largest b for which M = [[0, b], [0, 0]] meets G7 (ε ≤ 2^−8).
pub fn budget_boundary() -> (Path, f64) {
    let d = p2(-6);
    let path = path_of(&[
        mv(-1.0, -d),
        ln(1.0, -d),
        ln(1.0, d),
        ln(-1.0, d),
        PathCommand::Close,
    ]);
    let eps = |b: f64| (((b * 1.0) * crate::flat_reference::R) + p2(-14)) + p2(-45);
    let (mut lo, mut hi) = (p2(19).to_bits(), p2(21).to_bits());
    assert!(eps(f64::from_bits(lo)) <= p2(-8) && eps(f64::from_bits(hi)) > p2(-8));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if eps(f64::from_bits(mid)) <= p2(-8) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (path, f64::from_bits(lo))
}

/// The by-hand cases of design/016's testing plan, every boundary of F2,
/// F5 and G2 to G7 one ulp either side.
pub fn by_hand_inputs() -> Vec<FlatInput> {
    let nz = FillRule::NonZero;
    let input =
        |name: &str, path: Path, level: f64, placements: Vec<([f64; 4], [f64; 2])>| FlatInput {
            name: name.to_string(),
            path,
            rule: nz,
            level,
            placements,
        };
    let mut v = Vec::new();
    // Example 9.10 and the vertex rule's ties at ±0.5 subpixel.
    v.push(input(
        "9.10",
        square_9_10(),
        2.0,
        vec![
            (ID, [0.25, 0.0]),
            (ID, [1.0 / 64.0, 0.0]),
            (ID, [-1.0 / 64.0, 0.0]),
            (ID, [0.0, 1.0 / 64.0]),
            (ID, [0.0, -1.0 / 64.0]),
            (ID, [0.0, 0.0]),
            // rnd's ties in G5: C_x = rnd(2^44 + 0.5), C_y = rnd(2^43 − 1.5);
            // A00 = rnd(2^16 + 0.5), A11 = rnd(−2^16 − 0.5).
            (ID, [p2(-45), -3.0 * p2(-45)]),
            ([1.0 + p2(-17), 0.0, 0.0, -(1.0 + p2(-17))], [0.0, 0.0]),
            // G1.
            ([1.0, f64::NAN, 0.0, 1.0], [0.0, 0.0]),
            (ID, [0.0, f64::INFINITY]),
        ],
    ));
    // rnd's ties in F6: offsets of 2.5 g and −1.5 g from o (g = 2^−28).
    let g = p2(-28);
    v.push(input(
        "f6-ties",
        path_of(&[
            mv(0.0, 0.0),
            ln(2.0, 0.0),
            ln(1.0 + 2.5 * g, 0.5 - 1.5 * g),
            ln(1.0 - 1.5 * g, 0.5 + 2.5 * g),
            ln(0.0, 1.0),
        ]),
        2.0,
        vec![(ID, [0.0, 0.0])],
    ));
    // h = 0: one point twice, two zero-length stored segments kept.
    v.push(input(
        "h-zero",
        path_of(&[mv(3.0, 4.0), ln(3.0, 4.0)]),
        2.0,
        vec![(ID, [0.0, 0.0]), (ID, [0.5, -0.25])],
    ));
    // h = 0 at a huge coordinate: F4's (x_min·0.5) + (x_max·0.5) is
    // finite where (x_min + x_max)·0.5 would overflow.
    let huge = 1.5 * p2(1023);
    v.push(input(
        "h-zero-huge",
        path_of(&[mv(huge, -huge), ln(huge, -huge)]),
        2.0,
        vec![
            (ID, [0.0, 0.0]),
            ([p2(-1020), 0.0, 0.0, p2(-1020)], [0.0, 0.0]),
        ],
    ));
    // A single-vertex subpath, then a triangle with a zero-length LineTo.
    v.push(input(
        "single-vertex-and-zero-length",
        path_of(&[
            mv(1.0, 1.0),
            mv(0.0, 0.0),
            ln(4.0, 0.0),
            ln(4.0, 0.0),
            ln(0.0, 3.0),
            PathCommand::Close,
            mv(5.0, 5.0),
            PathCommand::Close,
        ]),
        2.0,
        vec![(ID, [0.0, 0.0]), ([0.5, 0.0, 0.0, 0.5], [0.125, 0.0])],
    ));
    // The empty path.
    v.push(input(
        "empty",
        Path::new(),
        1.0,
        vec![
            (ID, [0.0, 0.0]),
            ([8.0, 0.0, 0.0, 8.0], [p2(30), 0.0]),
            ([f64::NAN, 0.0, 0.0, 1.0], [0.0, 0.0]),
        ],
    ));
    // F1 errors and their order.
    v.push(input("f1-grammar", path_of(&[ln(1.0, 1.0)]), 1.0, vec![]));
    v.push(input(
        "f1-grammar-before-coordinate",
        path_of(&[mv(f64::NAN, 0.0), PathCommand::Close, ln(1.0, 1.0)]),
        f64::NAN,
        vec![],
    ));
    for (name, s) in [
        ("f1-level-zero", 0.0),
        ("f1-level-negative", -1.0),
        ("f1-level-nan", f64::NAN),
        ("f1-level-inf", f64::INFINITY),
    ] {
        v.push(input(name, square_9_10(), s, vec![]));
    }
    v.push(input(
        "f1-level-before-coordinate",
        path_of(&[mv(0.0, f64::INFINITY)]),
        -0.0,
        vec![],
    ));
    v.push(input(
        "f1-level-subnormal",
        path_of(&[mv(0.0, 0.0), ln(1.0, 0.0)]),
        f64::from_bits(1),
        vec![(ID, [0.0, 0.0])],
    ));
    v.push(input(
        "f1-non-finite-control-point",
        path_of(&[
            mv(0.0, 0.0),
            ln(1.0, 0.0),
            quad(f64::INFINITY, 0.0, 2.0, 2.0),
            ln(f64::NAN, 0.0),
        ]),
        1.0,
        vec![],
    ));
    // F2: r at 2^20 (the count fails), r just above (the curve fails), and
    // a curve error before a count error.
    let (s_at, s_above) = r_boundary_levels();
    v.push(input("f2-r-at-2^20", one_curve(1.0, false), s_at, vec![]));
    v.push(input(
        "f2-r-above-2^20",
        one_curve(1.0, false),
        s_above,
        vec![],
    ));
    let mut both = one_curve(1.0, false);
    both.commands.push(quad(0.0, 0.0, 1.0e300, 0.0));
    v.push(input("f2-curve-before-count", both, s_at, vec![]));
    v.push(input(
        "f2-overflowing-m",
        path_of(&[mv(0.0, 0.0), quad(1.0e308, 0.0, -1.0e308, 0.0)]),
        1.0,
        vec![],
    ));
    // F2: K's bit pattern decides n.
    let mq = k_decides_n(
        crate::flat_reference::K2,
        up(crate::flat_reference::K2),
        400,
    );
    v.push(input("f2-k2-decides-n", one_curve(mq, false), 1.0, vec![]));
    let mq2 = k_decides_n(
        crate::flat_reference::K2,
        down(crate::flat_reference::K2),
        400,
    );
    v.push(input(
        "f2-k2-down-decides-n",
        one_curve(mq2, false),
        1.0,
        vec![],
    ));
    let mc = k_decides_n(
        crate::flat_reference::K3,
        down(crate::flat_reference::K3),
        400,
    );
    v.push(input("f2-k3-decides-n", one_curve(mc, true), 1.0, vec![]));
    let mc2 = k_decides_n(
        crate::flat_reference::K3,
        up(crate::flat_reference::K3),
        400,
    );
    v.push(input(
        "f2-k3-up-decides-n",
        one_curve(mc2, true),
        1.0,
        vec![],
    ));
    // F5 at 2^−960 and 2^960, one ulp either side.
    v.push(input(
        "f5-h-2^-960",
        path_of(&[mv(0.0, 0.0), ln(p2(-959), 0.0)]),
        p2(958),
        // ‖M‖_F overflows to ∞ for m00 = 2^958 (m00·m00 > f64::MAX), so
        // G2 refuses it whatever s is; 2^500 is accepted (A00 = 0).
        vec![
            ([p2(958), 0.0, 0.0, 0.0], [0.0, 0.0]),
            ([p2(500), 0.0, 0.0, 0.0], [0.0, 0.0]),
        ],
    ));
    v.push(input(
        "f5-h-below-2^-960",
        path_of(&[mv(0.0, 0.0), ln(down(p2(-959)), 0.0)]),
        1.0,
        vec![],
    ));
    v.push(input(
        "f5-h-2^960",
        path_of(&[mv(0.0, 0.0), ln(p2(961), 0.0)]),
        1.0,
        vec![],
    ));
    v.push(input(
        "f5-h-below-2^960",
        path_of(&[mv(0.0, 0.0), ln(down(p2(961)), 0.0)]),
        2.0,
        vec![(ID, [0.0, 0.0]), ([p2(-960), 0.0, 0.0, 0.0], [0.0, 0.0])],
    ));
    // G2: ‖M‖_F = s exactly, one ulp either side.
    v.push(input(
        "g2-boundary",
        square_9_10(),
        1.0,
        vec![
            ([1.0, 0.0, 0.0, 0.0], [0.0, 0.0]),
            ([up(1.0), 0.0, 0.0, 0.0], [0.0, 0.0]),
            ([down(1.0), 0.0, 0.0, 0.0], [0.0, 0.0]),
        ],
    ));
    // G3: a corner at |32 x'| = 2^20 − 2 exactly, one ulp either side, on
    // x (positive) and y (negative); the bound reached only through t.
    let tx = (p2(15) - 1.0 / 16.0) - 2.0;
    let ty = -(p2(15) - 1.0 / 16.0);
    v.push(input(
        "g3-boundary",
        square_9_10(),
        2.0,
        vec![
            (ID, [tx, 0.0]),
            (ID, [up(tx), 0.0]),
            (ID, [down(tx), 0.0]),
            (ID, [0.0, ty]),
            (ID, [0.0, down(ty)]),
            (ID, [0.0, up(ty)]),
        ],
    ));
    // G4: Σ_0 = 2^36 exactly and one step above and below.
    let c = p2(35);
    v.push(input(
        "g4-boundary",
        path_of(&[
            mv(c - 1.0, 0.0),
            ln(c + 1.0, 0.0),
            ln(c, 1.0),
            PathCommand::Close,
        ]),
        2.0,
        vec![
            (ID, [-c, 0.0]),
            (ID, [-(c + p2(-16)), 0.0]),
            (ID, [-down(c), 0.0]),
        ],
    ));
    // G5: |A00| = 2^62 refused, one ulp below accepted, either sign.
    v.push(input(
        "g5-boundary",
        path_of(&[mv(0.0, 0.0)]),
        p2(18),
        vec![
            ([p2(18), 0.0, 0.0, 0.0], [0.25, 0.0]),
            ([down(p2(18)), 0.0, 0.0, 0.0], [0.25, 0.0]),
            ([0.0, 0.0, -p2(18), 0.0], [0.0, 0.0]),
            ([0.0, 0.0, -down(p2(18)), 0.0], [0.0, 0.0]),
        ],
    ));
    // G7: ε = 2^−8 at the largest b, one ulp either side.
    let (thin, b) = budget_boundary();
    v.push(input(
        "g7-boundary",
        thin,
        p2(21),
        vec![
            ([0.0, b, 0.0, 0.0], [0.0, 0.0]),
            ([0.0, up(b), 0.0, 0.0], [0.0, 0.0]),
            ([0.0, down(b), 0.0, 0.0], [0.0, 0.0]),
        ],
    ));
    // Curves at an ordinary size, two levels.
    let curvy = path_of(&[
        mv(0.0, 0.0),
        quad(2.0, 4.0, 4.0, 0.0),
        cubic([4.0, -3.0, 0.5, -2.0, 0.0, 0.0]),
        PathCommand::Close,
    ]);
    for (name, s) in [("curves-level-8", 8.0), ("curves-level-32", 32.0)] {
        v.push(input(
            name,
            curvy.clone(),
            s,
            vec![
                ([8.0, 0.0, 0.0, 8.0], [0.3, -0.7]),
                ([0.0, -5.0, 5.0, 0.0], [100.0, 100.0]),
            ],
        ));
    }
    v
}

/// F6's clamp cases: curves whose x is huge beside h, where R19's f64
/// evaluation puts a P_i outside the box and the stored q is the box
/// edge's; the same box with no point outside it, differing in one
/// coordinate; h = 0 with curves; and a P_i whose g_x is +∞.
pub fn clamp_inputs() -> Vec<FlatInput> {
    let nz = FillRule::NonZero;
    let input =
        |name: &str, path: Path, level: f64, placements: Vec<([f64; 4], [f64; 2])>| FlatInput {
            name: name.to_string(),
            path,
            rule: nz,
            level,
            placements,
        };
    // x = 1e20 (ulp 2^14) on every point, y in [0, 1]: o = (1e20, 0.5),
    // h = 0.5, e = −29, so one ulp of x is 2^43 grid steps and both x
    // edges are g_x = 0. M scales x by 2^−40 and t brings the path near
    // the origin.
    let x = 1.0e20;
    let near = |m11: f64| {
        let m = [p2(-40), 0.0, 0.0, m11];
        (m, [-(x * p2(-40)) + 10.25, 3.0])
    };
    let (xg, d) = (1.0e200, p2(-500));
    vec![
        // n = 3; P_1 evaluates to x + 2^14.
        input(
            "clamp-quad-huge-x",
            path_of(&[mv(x, 0.0), quad(x, 1.0, x, 1.0)]),
            1.0,
            vec![near(1.0)],
        ),
        // The control point's y 0.75 instead of 1: n = 2, P_1 evaluates to x.
        input(
            "clamp-quad-huge-x-inside",
            path_of(&[mv(x, 0.0), quad(x, 0.75, x, 1.0)]),
            1.0,
            vec![near(1.0)],
        ),
        // n = 8; P_1 evaluates to x + 2^14 and P_3 to x − 2^14.
        input(
            "clamp-cubic-huge-x",
            path_of(&[mv(x, 0.0), cubic([x, 1.0, x, 0.0, x, 1.0])]),
            2.0,
            vec![near(2.0)],
        ),
        // h = 0 with curves: m = 0, n = 1, every q is 0.
        input(
            "clamp-h-zero-curves",
            path_of(&[
                mv(x, -3.0),
                quad(x, -3.0, x, -3.0),
                cubic([x, -3.0, x, -3.0, x, -3.0]),
            ]),
            1.0,
            vec![([p2(-60), 0.0, 0.0, 1.0], [-(x * p2(-60)), 3.0])],
        ),
        // x = 1e200, y in [0, 2^−500]: h = 2^−501, e = −529. At s = 2^501,
        // n = 5 and P_1's x evaluates above 1e200 by about 3.4e184, so
        // (P_x − o_x)·2^529 is +∞ and the clamp gives g_x(x_max) = 0.
        input(
            "clamp-g-infinite",
            path_of(&[mv(xg, 0.0), quad(xg, d, xg, 0.0)]),
            p2(501),
            vec![([p2(-680), 0.0, 0.0, p2(490)], [0.25, 0.5])],
        ),
    ]
}

// --------------------------------------------------------- generated cases

/// The smallest power of two at least `v` (> 0, finite).
pub fn level_for(v: f64) -> f64 {
    let mut s = p2(v.log2().floor().clamp(-1000.0, 1000.0) as i32);
    while s < v {
        s *= 2.0;
    }
    s
}

fn rotation(theta: f64) -> [f64; 4] {
    let (s, c) = theta.sin_cos();
    [c, -s, s, c]
}

/// A random path of 1 to 3 subpaths, each a `MoveTo` and 0 to 4 commands
/// (lines, quadratics, cubics, zero-length lines), maybe closed, points
/// within `size` of `centre` (sometimes on a grid of size / 8).
pub fn random_path(rng: &mut Rng, size: f64, centre: [f64; 2]) -> Path {
    let grid = rng.below(3) == 0;
    let pt = |rng: &mut Rng| {
        let mut u = [rng.uniform(-1.0, 1.0), rng.uniform(-1.0, 1.0)];
        if grid {
            u = u.map(|v| (v * 8.0).round() / 8.0);
        }
        Point::new(centre[0] + size * u[0], centre[1] + size * u[1])
    };
    let mut p = Path::new();
    for _ in 0..1 + rng.below(3) {
        let start = pt(rng);
        let mut cur = start;
        p.commands.push(PathCommand::MoveTo(start));
        for _ in 0..rng.below(5) {
            let cmd = match rng.below(10) {
                0..=3 => PathCommand::LineTo(pt(rng)),
                4..=6 => PathCommand::QuadTo(pt(rng), pt(rng)),
                7 | 8 => PathCommand::CubicTo(pt(rng), pt(rng), pt(rng)),
                _ => PathCommand::LineTo(cur),
            };
            cur = match cmd {
                PathCommand::LineTo(q)
                | PathCommand::QuadTo(_, q)
                | PathCommand::CubicTo(_, _, q) => q,
                _ => cur,
            };
            p.commands.push(cmd);
        }
        if rng.below(2) == 0 {
            p.commands.push(PathCommand::Close);
        }
    }
    p
}

/// Seeded paths, levels and placements: placed sizes of 2^2 to 2^8 px,
/// levels powers of two or arbitrary, similarities, shears and
/// reflections under ‖M‖_F ≤ s with fractional t, and placements refused
/// by level, range and origin.
pub fn generated_inputs(seed: u64, count: usize) -> Vec<FlatInput> {
    let mut rng = Rng::new(seed);
    (0..count)
        .map(|i| {
            let s = if rng.below(3) == 0 {
                rng.uniform(0.3, 40.0)
            } else {
                p2(rng.range(-2, 5) as i32)
            };
            let size = rng.uniform(2.0, 8.0).exp2() / s;
            let centre = if rng.below(2) == 0 {
                [0.0, 0.0]
            } else {
                let far = rng.uniform(0.0, 14.0).exp2() / s;
                [rng.uniform(-far, far), rng.uniform(-far, far)]
            };
            let path = random_path(&mut rng, size, centre);
            let rule = if rng.below(2) == 0 {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            };
            let mut placements = Vec::new();
            // Placed about `at` px.
            let place_at = |m: [f64; 4], at: [f64; 2]| {
                [
                    at[0] - ((m[0] * centre[0]) + (m[1] * centre[1])),
                    at[1] - ((m[2] * centre[0]) + (m[3] * centre[1])),
                ]
            };
            for j in 0..4 {
                let f = s * rng.uniform(0.25, 1.0);
                let mut m = match j {
                    0 => rotation(rng.uniform(0.0, core::f64::consts::TAU)),
                    1 => {
                        let sh = rng.uniform(-3.0, 3.0);
                        [1.0, sh, 0.0, 1.0]
                    }
                    2 => [1.0, 0.0, 0.0, -rng.uniform(0.2, 1.0)],
                    _ => rotation(rng.uniform(0.0, 6.0)),
                };
                let k = f / frobenius(m);
                m = m.map(|v| v * k);
                let at = [rng.uniform(-2000.0, 2000.0), rng.uniform(-2000.0, 2000.0)];
                let mut t = place_at(m, at);
                if j == 1 {
                    t = t.map(|v| (v * 64.0).round() / 64.0);
                }
                if j == 3 {
                    match rng.below(4) {
                        0 => m = m.map(|v| v * rng.uniform(1.01, 2.0) * s / f),
                        1 => t[0] += p2(16),
                        2 => t = [rng.range(-64, 64) as f64 / 64.0, 0.5],
                        _ => {}
                    }
                }
                placements.push((m, t));
            }
            FlatInput {
                name: format!("generated-{i}"),
                path,
                rule,
                level: s,
                placements,
            }
        })
        .collect()
}

/// Every input of the fixture file.
pub fn fixture_inputs() -> Vec<FlatInput> {
    let mut v = by_hand_inputs();
    v.extend(generated_inputs(FIXTURE_SEED, FIXTURE_GENERATED));
    v
}

// --------------------------------------------------------- expected data

/// A flattened path as the fixture states it.
#[derive(Clone, Debug, PartialEq)]
pub struct ExpectedFlat {
    /// F3 to F5, `None` for the empty path.
    pub figures: Option<Figures>,
    /// Q.
    pub q_max: [u32; 2],
    /// The stored points.
    pub points: Vec<[i32; 2]>,
    /// One past each subpath's last point.
    pub subpath_ends: Vec<u32>,
    /// The stored segment count.
    pub segments: usize,
}

/// A placement's expected outcome.
#[derive(Clone, Debug, PartialEq)]
pub enum ExpectedPlace {
    /// Accepted: A, C and one vertex per stored point.
    Accepted {
        /// A00, A01, A10, A11.
        a: [i64; 4],
        /// C_x, C_y.
        c: [i64; 2],
        /// The vertices.
        vertices: Vec<[i32; 2]>,
    },
    /// The empty path: accepted, no segments.
    Empty,
    /// An error (G1) or a refusal.
    Failed(ErrorClass),
}

/// One placement of a case.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceCase {
    /// M.
    pub m: [f64; 4],
    /// t.
    pub t: [f64; 2],
    /// What placing must give.
    pub expected: ExpectedPlace,
}

/// One case of `fixtures/flatten.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatCase {
    /// The case's name.
    pub name: String,
    /// The path.
    pub path: Path,
    /// The rule.
    pub rule: FillRule,
    /// The level.
    pub level: f64,
    /// The flattened path or the error.
    pub flat: Result<ExpectedFlat, ErrorClass>,
    /// The placements (none when flattening fails).
    pub placements: Vec<PlaceCase>,
}

fn expected_flat(r: &RefFlat) -> ExpectedFlat {
    ExpectedFlat {
        figures: r.figures,
        q_max: r.q_max,
        points: r.points.clone(),
        subpath_ends: r.subpath_ends.clone(),
        segments: r.segment_count(),
    }
}

/// The reference's expected outcome of one placement.
pub fn expected_place(r: &RefFlat, m: [f64; 4], t: [f64; 2]) -> ExpectedPlace {
    match place_ref(r, m, t) {
        Ok(None) => ExpectedPlace::Empty,
        Ok(Some(p)) => {
            budget_ratio(r, m, t, &p);
            ExpectedPlace::Accepted {
                a: p.a.map(|v| i64::try_from(v).expect("A within i64")),
                c: p.c.map(|v| i64::try_from(v).expect("C within i64")),
                vertices: vertices_ref(r, &p),
            }
        }
        Err(e) => ExpectedPlace::Failed(ErrorClass::of_place(e)),
    }
}

/// The reference's case for an input.
pub fn expected_case(input: &FlatInput) -> FlatCase {
    let flat = flatten_ref(&input.path, input.rule, input.level);
    let placements = match &flat {
        Ok(r) => input
            .placements
            .iter()
            .map(|&(m, t)| PlaceCase {
                m,
                t,
                expected: expected_place(r, m, t),
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    FlatCase {
        name: input.name.clone(),
        path: input.path.clone(),
        rule: input.rule,
        level: input.level,
        flat: flat
            .as_ref()
            .map(expected_flat)
            .map_err(|&e| ErrorClass::of_flat(e)),
        placements,
    }
}

// ------------------------------------------------------------- the file

#[derive(Serialize, Deserialize)]
struct RawFile {
    cases: Vec<RawCase>,
    #[serde(default)]
    clamp: Vec<RawCase>,
}

#[derive(Serialize, Deserialize)]
struct RawCase {
    name: String,
    path: Vec<Vec<String>>,
    rule: String,
    level: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    error: Option<RawError>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    flat: Option<RawFlat>,
    #[serde(default)]
    placements: Vec<RawPlace>,
}

#[derive(Serialize, Deserialize)]
struct RawError {
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    command: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    grammar: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct RawFlat {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    bbox: Option<[String; 4]>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    origin: Option<[String; 2]>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    h: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    e: Option<i32>,
    q_max: [u32; 2],
    points: Vec<[i32; 2]>,
    ends: Vec<u32>,
    segments: usize,
}

#[derive(Serialize, Deserialize)]
struct RawPlace {
    m: [String; 4],
    t: [String; 2],
    outcome: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    a: Option<[i64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    c: Option<[i64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    vertices: Option<Vec<[i32; 2]>>,
}

fn hex(v: f64) -> String {
    format!("{:016x}", v.to_bits())
}

fn unhex(s: &str) -> f64 {
    assert_eq!(s.len(), 16, "f64 bit pattern {s:?}");
    f64::from_bits(u64::from_str_radix(s, 16).expect("hex"))
}

fn grammar_name(e: PathGrammarError) -> &'static str {
    match e {
        PathGrammarError::DrawingWithoutMoveTo => "DrawingWithoutMoveTo",
        PathGrammarError::CommandAfterClose => "CommandAfterClose",
        PathGrammarError::CloseWithoutMoveTo => "CloseWithoutMoveTo",
    }
}

const REFUSALS: [(Refusal, &str); 6] = [
    (Refusal::Level, "level"),
    (Refusal::Range, "range"),
    (Refusal::Origin, "origin"),
    (Refusal::Matrix, "matrix"),
    (Refusal::Rows, "rows"),
    (Refusal::Budget, "budget"),
];

fn raw_error(e: ErrorClass) -> RawError {
    let (kind, command, grammar) = match e {
        ErrorClass::Grammar { command, error } => (
            "grammar",
            Some(command),
            Some(grammar_name(error).to_string()),
        ),
        ErrorClass::Level => ("level", None, None),
        ErrorClass::NonFinitePoint { command } => ("non-finite-point", Some(command), None),
        ErrorClass::TooManySegments => ("too-many-segments", None, None),
        ErrorClass::Extent => ("extent", None, None),
        other => panic!("not a flatten error: {other:?}"),
    };
    RawError {
        kind: kind.to_string(),
        command,
        grammar,
    }
}

fn error_of(r: &RawError) -> ErrorClass {
    let command = || r.command.expect("the error names its command");
    match r.kind.as_str() {
        "grammar" => ErrorClass::Grammar {
            command: command(),
            error: match r.grammar.as_deref() {
                Some("DrawingWithoutMoveTo") => PathGrammarError::DrawingWithoutMoveTo,
                Some("CommandAfterClose") => PathGrammarError::CommandAfterClose,
                Some("CloseWithoutMoveTo") => PathGrammarError::CloseWithoutMoveTo,
                other => panic!("grammar error {other:?}"),
            },
        },
        "level" => ErrorClass::Level,
        "non-finite-point" => ErrorClass::NonFinitePoint { command: command() },
        "too-many-segments" => ErrorClass::TooManySegments,
        "extent" => ErrorClass::Extent,
        other => panic!("flatten error kind {other:?}"),
    }
}

fn raw_path(p: &Path) -> Vec<Vec<String>> {
    p.commands
        .iter()
        .map(|c| {
            let (tag, pts): (&str, Vec<Point>) = match *c {
                PathCommand::MoveTo(p) => ("M", vec![p]),
                PathCommand::LineTo(p) => ("L", vec![p]),
                PathCommand::QuadTo(a, p) => ("Q", vec![a, p]),
                PathCommand::CubicTo(a, b, p) => ("C", vec![a, b, p]),
                PathCommand::Close => ("Z", vec![]),
            };
            let mut v = vec![tag.to_string()];
            for p in pts {
                v.push(hex(p.x));
                v.push(hex(p.y));
            }
            v
        })
        .collect()
}

fn path_from(raw: &[Vec<String>]) -> Path {
    let mut path = Path::new();
    for cmd in raw {
        let pts: Vec<Point> = cmd[1..]
            .chunks(2)
            .map(|xy| Point::new(unhex(&xy[0]), unhex(&xy[1])))
            .collect();
        path.commands.push(match (cmd[0].as_str(), pts.as_slice()) {
            ("M", [p]) => PathCommand::MoveTo(*p),
            ("L", [p]) => PathCommand::LineTo(*p),
            ("Q", [c, p]) => PathCommand::QuadTo(*c, *p),
            ("C", [a, b, p]) => PathCommand::CubicTo(*a, *b, *p),
            ("Z", []) => PathCommand::Close,
            _ => panic!("malformed command {cmd:?}"),
        });
    }
    path
}

fn rule_name(r: FillRule) -> &'static str {
    match r {
        FillRule::NonZero => "nonzero",
        FillRule::EvenOdd => "evenodd",
    }
}

fn raw_case(c: &FlatCase) -> RawCase {
    let (error, flat) = match &c.flat {
        Err(e) => (Some(raw_error(*e)), None),
        Ok(f) => (
            None,
            Some(RawFlat {
                bbox: f.figures.map(|g| g.bbox.map(hex)),
                origin: f.figures.map(|g| g.origin.map(hex)),
                h: f.figures.map(|g| hex(g.h)),
                e: f.figures.map(|g| g.e),
                q_max: f.q_max,
                points: f.points.clone(),
                ends: f.subpath_ends.clone(),
                segments: f.segments,
            }),
        ),
    };
    let placements = c
        .placements
        .iter()
        .map(|p| {
            let (outcome, a, cc, vertices) = match &p.expected {
                ExpectedPlace::Accepted { a, c, vertices } => (
                    "accepted".to_string(),
                    Some(*a),
                    Some(*c),
                    Some(vertices.clone()),
                ),
                ExpectedPlace::Empty => ("empty".to_string(), None, None, None),
                ExpectedPlace::Failed(ErrorClass::NonFiniteTransform) => {
                    ("non-finite-transform".to_string(), None, None, None)
                }
                ExpectedPlace::Failed(ErrorClass::Refused(r)) => {
                    let name = REFUSALS.iter().find(|x| x.0 == *r).expect("a refusal").1;
                    (name.to_string(), None, None, None)
                }
                ExpectedPlace::Failed(other) => panic!("not a place outcome: {other:?}"),
            };
            RawPlace {
                m: p.m.map(hex),
                t: p.t.map(hex),
                outcome,
                a,
                c: cc,
                vertices,
            }
        })
        .collect();
    RawCase {
        name: c.name.clone(),
        path: raw_path(&c.path),
        rule: rule_name(c.rule).to_string(),
        level: hex(c.level),
        error,
        flat,
        placements,
    }
}

fn case_of(r: RawCase) -> FlatCase {
    let flat = match (r.error, r.flat) {
        (Some(e), None) => Err(error_of(&e)),
        (None, Some(f)) => Ok(ExpectedFlat {
            figures: match (f.bbox, f.origin, f.h, f.e) {
                (Some(b), Some(o), Some(h), Some(e)) => Some(Figures {
                    bbox: b.each_ref().map(|s| unhex(s)),
                    origin: o.each_ref().map(|s| unhex(s)),
                    h: unhex(&h),
                    e,
                }),
                (None, None, None, None) => None,
                _ => panic!("{}: partial figures", r.name),
            },
            q_max: f.q_max,
            points: f.points,
            subpath_ends: f.ends,
            segments: f.segments,
        }),
        _ => panic!("{}: needs exactly one of error and flat", r.name),
    };
    let placements = r
        .placements
        .into_iter()
        .map(|p| PlaceCase {
            m: p.m.each_ref().map(|s| unhex(s)),
            t: p.t.each_ref().map(|s| unhex(s)),
            expected: match p.outcome.as_str() {
                "accepted" => ExpectedPlace::Accepted {
                    a: p.a.expect("a"),
                    c: p.c.expect("c"),
                    vertices: p.vertices.expect("vertices"),
                },
                "empty" => ExpectedPlace::Empty,
                "non-finite-transform" => ExpectedPlace::Failed(ErrorClass::NonFiniteTransform),
                other => ExpectedPlace::Failed(ErrorClass::Refused(
                    REFUSALS
                        .iter()
                        .find(|x| x.1 == other)
                        .unwrap_or_else(|| panic!("outcome {other:?}"))
                        .0,
                )),
            },
        })
        .collect();
    FlatCase {
        name: r.name,
        path: path_from(&r.path),
        rule: match r.rule.as_str() {
            "nonzero" => FillRule::NonZero,
            "evenodd" => FillRule::EvenOdd,
            other => panic!("rule {other:?}"),
        },
        level: unhex(&r.level),
        flat,
        placements,
    }
}

fn case_lines(cases: &[FlatCase]) -> String {
    let lines: Vec<String> = cases
        .iter()
        .map(|c| serde_json::to_string(&raw_case(c)).expect("serializes"))
        .collect();
    lines.join(",\n")
}

/// The fixture file's text for these cases: one case per line.
pub fn fixture_text(cases: &[FlatCase]) -> String {
    format!("{{\"cases\":[\n{}\n]}}\n", case_lines(cases))
}

/// The fixture file's text for these cases and these clamp cases.
pub fn fixture_file_text(cases: &[FlatCase], clamp: &[FlatCase]) -> String {
    format!(
        "{{\"cases\":[\n{}\n],\n\"clamp\":[\n{}\n]}}\n",
        case_lines(cases),
        case_lines(clamp)
    )
}

/// The fixture file's text as the reference writes it now.
pub fn reference_fixture_text() -> String {
    let cases: Vec<FlatCase> = fixture_inputs().iter().map(expected_case).collect();
    let clamp: Vec<FlatCase> = clamp_inputs().iter().map(expected_case).collect();
    fixture_file_text(&cases, &clamp)
}

/// The path of the fixture file in the source tree.
pub fn fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/flatten.json")
}

/// The cases of `fixtures/flatten.json` (compiled in), its `clamp`
/// excluded.
pub fn flatten_cases() -> &'static [FlatCase] {
    static CASES: OnceLock<Vec<FlatCase>> = OnceLock::new();
    CASES.get_or_init(|| parse_fixture(FLATTEN_JSON))
}

/// The clamp cases of `fixtures/flatten.json` (compiled in).
pub fn clamp_cases() -> &'static [FlatCase] {
    static CASES: OnceLock<Vec<FlatCase>> = OnceLock::new();
    CASES.get_or_init(|| parse_clamp_fixture(FLATTEN_JSON))
}

/// Parses a fixture text's `cases`.
pub fn parse_fixture(text: &str) -> Vec<FlatCase> {
    serde_json::from_str::<RawFile>(text)
        .expect("flatten.json parses")
        .cases
        .into_iter()
        .map(case_of)
        .collect()
}

/// Parses a fixture text's `clamp`.
pub fn parse_clamp_fixture(text: &str) -> Vec<FlatCase> {
    serde_json::from_str::<RawFile>(text)
        .expect("flatten.json parses")
        .clamp
        .into_iter()
        .map(case_of)
        .collect()
}

// ------------------------------------------------------------ the checks

/// The failures of a check, as messages; empty when it passes.
pub type Failures = Vec<String>;

fn bits_eq(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits()
}

/// Compares the implementation's flattened path with the expected one.
fn compare_flat(
    name: &str,
    got: &FlatPath,
    rule: FillRule,
    level: f64,
    want: &ExpectedFlat,
) -> Option<String> {
    let mut diffs = Vec::new();
    if got.rule != rule {
        diffs.push(format!("rule {:?}", got.rule));
    }
    if !bits_eq(got.level, level) {
        diffs.push(format!("level {:?}", got.level));
    }
    if let Some(f) = want.figures {
        if !(0..4).all(|i| bits_eq(got.bbox[i], f.bbox[i])) {
            diffs.push(format!("bbox {:?} want {:?}", got.bbox, f.bbox));
        }
        if !(0..2).all(|i| bits_eq(got.origin[i], f.origin[i])) {
            diffs.push(format!("origin {:?} want {:?}", got.origin, f.origin));
        }
        if !bits_eq(got.half_extent, f.h) {
            diffs.push(format!("h {:?} want {:?}", got.half_extent, f.h));
        }
        if got.exp != f.e {
            diffs.push(format!("e {} want {}", got.exp, f.e));
        }
    }
    if got.q_max != want.q_max {
        diffs.push(format!("Q {:?} want {:?}", got.q_max, want.q_max));
    }
    if got.points != want.points {
        let first = got
            .points
            .iter()
            .zip(&want.points)
            .position(|(a, b)| a != b);
        diffs.push(format!(
            "points: {} want {}, first difference at {first:?}",
            got.points.len(),
            want.points.len()
        ));
    }
    if got.subpath_ends != want.subpath_ends {
        diffs.push(format!(
            "ends {:?} want {:?}",
            got.subpath_ends, want.subpath_ends
        ));
    }
    (!diffs.is_empty()).then(|| format!("{name}: flatten: {}", diffs.join("; ")))
}

/// The expected prepared fill of an accepted placement.
fn expected_segments(want: &ExpectedFlat, vertices: &[[i32; 2]]) -> Vec<Segment> {
    let r = RefFlat {
        rule: FillRule::NonZero,
        level: 1.0,
        figures: want.figures,
        q_max: want.q_max,
        points: want.points.clone(),
        unrounded: Vec::new(),
        subpath_ends: want.subpath_ends.clone(),
    };
    segments_ref(&r, vertices)
}

/// Places one case's placements with the implementation and compares.
fn check_placements(
    f: &FlatFns,
    case: &FlatCase,
    got: &FlatPath,
    want: &ExpectedFlat,
    out: &mut Failures,
) {
    for (i, p) in case.placements.iter().enumerate() {
        let m = Transform::new(p.m[0], p.m[1], p.m[2], p.m[3]);
        let res = (f.place)(got, m, p.t);
        let tag = format!("{} placement {i} (M {:?}, t {:?})", case.name, p.m, p.t);
        match (&p.expected, res) {
            (ExpectedPlace::Accepted { a, c, vertices }, Ok(placed)) => {
                if placed.a != *a || placed.c != *c {
                    out.push(format!(
                        "{tag}: A {:?} C {:?}, want {a:?} {c:?}",
                        placed.a, placed.c
                    ));
                    continue;
                }
                for (q, v) in want.points.iter().zip(vertices) {
                    let x = (f.transform_point)(&placed, *q);
                    if x != *v {
                        out.push(format!("{tag}: q {q:?} gives {x:?}, want {v:?}"));
                        break;
                    }
                }
                let prepared = (f.transform_flat)(got, &placed);
                // "Conformance compares them in this order (R47)" (R19b):
                // the segments are compared in order, not as a multiset.
                if prepared.rule != case.rule
                    || prepared.segments != expected_segments(want, vertices)
                {
                    out.push(format!(
                        "{tag}: transform_flat differs ({} segments)",
                        prepared.segments.len()
                    ));
                }
            }
            (ExpectedPlace::Empty, Ok(placed)) => {
                let prepared = (f.transform_flat)(got, &placed);
                if !prepared.segments.is_empty() {
                    out.push(format!("{tag}: the empty path gave segments"));
                }
            }
            (ExpectedPlace::Failed(e), Err(err)) => {
                let class = (f.classify)(&err);
                if class != *e {
                    out.push(format!("{tag}: {err:?} ({class:?}), want {e:?}"));
                }
            }
            (want, got) => out.push(format!("{tag}: {got:?}, want {want:?}")),
        }
    }
}

/// Checks one case: flatten, and (when `place` is set) every placement.
pub fn check_case(f: &FlatFns, case: &FlatCase, place: bool, out: &mut Failures) {
    let got = (f.flatten)(&case.path, case.rule, case.level);
    match (&case.flat, got) {
        (Ok(want), Ok(flat)) => {
            if let Some(d) = compare_flat(&case.name, &flat, case.rule, case.level, want) {
                out.push(d);
                return;
            }
            if place {
                check_placements(f, case, &flat, want, out);
            }
        }
        (Err(e), Err(err)) => {
            let class = (f.classify)(&err);
            if class != *e {
                out.push(format!(
                    "{}: flatten gave {err:?} ({class:?}), want {e:?}",
                    case.name
                ));
            }
        }
        (want, got) => out.push(format!(
            "{}: flatten gave {got:?}, want {want:?}",
            case.name
        )),
    }
}

/// Every fixture case, flatten only (step p3-1).
pub fn check_flatten_fixtures(f: &FlatFns) -> Failures {
    let mut out = Vec::new();
    for c in flatten_cases() {
        check_case(f, c, false, &mut out);
    }
    out
}

/// Every fixture case, flatten and place (step p3-2).
pub fn check_place_fixtures(f: &FlatFns) -> Failures {
    let mut out = Vec::new();
    for c in flatten_cases() {
        check_case(f, c, true, &mut out);
    }
    out
}

/// Every clamp case of the fixture: flatten, and (when `place` is set)
/// every placement.
pub fn check_clamp_fixtures(f: &FlatFns, place: bool) -> Failures {
    let mut out = Vec::new();
    for c in clamp_cases() {
        check_case(f, c, place, &mut out);
    }
    out
}

/// Inputs computed by the reference now and checked like fixture cases.
pub fn check_inputs(f: &FlatFns, inputs: &[FlatInput], place: bool) -> Failures {
    let mut out = Vec::new();
    for input in inputs {
        check_case(f, &expected_case(input), place, &mut out);
    }
    out
}

/// The corpus's paths (when present) under seeded similarities, shears up
/// to refusal and fractional translations, at two levels (the smallest
/// power of two at least ‖M‖_F, and four times it): every `step`-th path.
/// `None` when the corpus is absent.
pub fn corpus_inputs(step: usize, seed: u64) -> Option<Vec<FlatInput>> {
    let dir = crate::corpus::corpus_tests_dir();
    if !dir.is_dir() {
        return None;
    }
    let manifest = std::fs::read_to_string(crate::corpus::manifest_path()).expect("manifest");
    let mut paths = Vec::new();
    for rel in crate::corpus::manifest_entries(&manifest) {
        if let Ok(scene) = crate::corpus::load_svg(&dir.join(rel)) {
            let desc = crate::scene::from_corpus(&scene);
            paths.extend(desc.fills.values().map(|f| f.path.clone()));
        }
    }
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    for (i, path) in paths.iter().enumerate().step_by(step.max(1)) {
        let theta = rng.uniform(0.0, core::f64::consts::TAU);
        let k = rng.uniform(-1.0, 2.0).exp2();
        let sim = rotation(theta).map(|v| v * k);
        let sh = rng.uniform(-6.0, 8.0).exp2();
        let shear = [k, k * sh, 0.0, k];
        let t = [rng.uniform(-100.0, 100.0), rng.uniform(-100.0, 100.0)];
        for (j, m) in [sim, shear].into_iter().enumerate() {
            let s = level_for(frobenius(m));
            for (l, s) in [s, 4.0 * s].into_iter().enumerate() {
                out.push(FlatInput {
                    name: format!("corpus-{i}-{j}-{l}"),
                    path: path.clone(),
                    rule: FillRule::NonZero,
                    level: s,
                    placements: vec![(m, t), (m, [0.0, 0.0])],
                });
            }
        }
    }
    Some(out)
}

// ---------------------------------------------------------- the adapters

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Color, Fill, Frame, Instance, RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target,
    TileSize,
};

use crate::compare::compare_exact;
use crate::goldens::{self, Golden, GoldenScene};

/// How the adapters prepared fills on the calling thread since the last
/// [`reset_adapter_counts`]: by R19b, or by R19 after a refusal or an
/// error of R19b (D-57), by kind. The counts are per thread, so tests
/// running in parallel do not see each other's fills; the checks that
/// take a [`crate::PrepareFn`] call it on the calling thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterCounts {
    /// Fills prepared by R19b.
    pub second: usize,
    /// Fills R19b refused, by refusal (G2 to G7), then prepared by R19.
    pub refused: BTreeMap<String, usize>,
    /// Fills on which `flatten` or `place` gave an error, by the error's
    /// variant, then prepared by R19 (whose own error, if any, is the
    /// fill's).
    pub errors: BTreeMap<String, usize>,
}

impl AdapterCounts {
    /// The fills prepared by R19 after R19b declined them.
    pub fn fallbacks(&self) -> usize {
        self.refused.values().sum::<usize>() + self.errors.values().sum::<usize>()
    }

    /// Every fill counted.
    pub fn total(&self) -> usize {
        self.second + self.fallbacks()
    }

    /// Adds `other`'s counts to these.
    pub fn add(&mut self, other: &Self) {
        self.second += other.second;
        for (k, v) in &other.refused {
            *self.refused.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &other.errors {
            *self.errors.entry(k.clone()).or_default() += v;
        }
    }
}

thread_local! {
    static COUNTS: RefCell<AdapterCounts> = RefCell::new(AdapterCounts::default());
}

/// The calling thread's adapter counts.
pub fn adapter_counts() -> AdapterCounts {
    COUNTS.with(|c| c.borrow().clone())
}

/// Zeroes the calling thread's adapter counts.
pub fn reset_adapter_counts() {
    COUNTS.with(|c| *c.borrow_mut() = AdapterCounts::default());
}

/// The calling thread's adapter counts, zeroing them.
pub fn take_adapter_counts() -> AdapterCounts {
    COUNTS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// The name of an error's variant, such as `TooManySegments`.
fn variant_name(e: &Error) -> String {
    let text = format!("{e:?}");
    text.split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The level the adapters use: the smallest power of two at least ‖M‖_F
/// (design/016 "Levels"), with ‖M‖_F as G2 computes it. A non-finite
/// ‖M‖_F gives a level that `flatten` or `place` rejects, so such a fill
/// goes to R19.
pub fn second_level(m: Transform) -> f64 {
    level_for(frobenius([m.m00, m.m01, m.m10, m.m11]))
}

/// Prepares `fill` by R19b at `level` under (M, t), M the fill's
/// transform: `flatten`, `place`, `transform_flat`. On any refusal or
/// error of R19b the fill is prepared by `spinext_core::prepare` (D-57),
/// which ignores t. Counted in the calling thread's [`AdapterCounts`].
pub fn prepare_second_at(fill: &Fill, level: f64, t: [f64; 2]) -> Result<PreparedFill, Error> {
    let second = spinext_core::flatten(&fill.path, fill.rule, level).and_then(|flat| {
        let placed = spinext_core::place(&flat, fill.transform, t)?;
        Ok(spinext_core::transform_flat(&flat, &placed))
    });
    match second {
        Ok(prepared) => {
            COUNTS.with(|c| c.borrow_mut().second += 1);
            Ok(prepared)
        }
        Err(e) => {
            COUNTS.with(|c| {
                let mut c = c.borrow_mut();
                match e {
                    Error::Refused(r) => *c.refused.entry(format!("{r:?}")).or_default() += 1,
                    _ => *c.errors.entry(variant_name(&e)).or_default() += 1,
                }
            });
            spinext_core::prepare(fill)
        }
    }
}

/// The adapter (design/016 "Conformance"), a [`crate::PrepareFn`]: R19b
/// at [`second_level`] with t = (0, 0), falling back to R19 as
/// [`prepare_second_at`] does.
pub fn prepare_second(fill: &Fill) -> Result<PreparedFill, Error> {
    prepare_second_at(fill, second_level(fill.transform), [0.0, 0.0])
}

/// The seed of [`seeded_t`].
pub const SHIFT_SEED: u64 = 0x016f_33a7;

/// A fractional translation for `fill`, each coordinate in [−1/2, 1/2):
/// the FNV-1a hash of [`SHIFT_SEED`] and the fill's bits (every
/// coordinate, the rule, the transform), split into two 53-bit fractions.
/// A function of the fill alone, so that equal fills get equal t.
pub fn seeded_t(fill: &Fill) -> [f64; 2] {
    let mut h = crate::hash::Fnv1a64::new();
    h.write(&SHIFT_SEED.to_le_bytes());
    let mut point = |p: &Point| {
        h.write(&p.x.to_bits().to_le_bytes());
        h.write(&p.y.to_bits().to_le_bytes());
    };
    for cmd in &fill.path.commands {
        match cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => point(p),
            PathCommand::QuadTo(a, b) => {
                point(a);
                point(b);
            }
            PathCommand::CubicTo(a, b, c) => {
                point(a);
                point(b);
                point(c);
            }
            PathCommand::Close => {}
        }
    }
    let m = fill.transform;
    for v in [m.m00, m.m01, m.m10, m.m11] {
        h.write(&v.to_bits().to_le_bytes());
    }
    h.write(&[u8::from(fill.rule == FillRule::EvenOdd)]);
    let a = h.finish();
    let b = crate::rng::Rng::new(a).next_u64();
    let unit = |v: u64| (v >> 11) as f64 * p2(-53) - 0.5;
    [unit(a), unit(b)]
}

/// The second adapter, a [`crate::PrepareFn`]: R19b at [`second_level`]
/// with t = [`seeded_t`] of the fill, falling back to R19 (without t) as
/// [`prepare_second_at`] does.
///
/// How t reaches the fill: the adapter passes it to `place` as the
/// placement's translation, so the prepared fill is the path under M
/// moved by t, a fraction of a pixel. The checks it runs (11 and 14)
/// expect no image of their own: each compares a play with retained
/// rasters and minimal damage with a play that rebuilds every raster
/// with the same function, so the expected frame is this adapter's
/// rendering of the same fill, and it is right because t depends only
/// on the fill. Their damage stays sufficient because |t| ≤ 1/2 px and
/// the generators' bounds ([`crate::scene::fill_bounds`]) have a margin
/// of one pixel on every side.
pub fn prepare_second_shifted(fill: &Fill) -> Result<PreparedFill, Error> {
    prepare_second_at(fill, second_level(fill.transform), seeded_t(fill))
}

/// The reference's R19b preparation of `fill` at `level` under
/// (M, t) ([`crate::flat_reference`]): `None` when R19b refuses the fill
/// or `flatten` fails, else its segments in order.
pub fn second_reference(fill: &Fill, level: f64, t: [f64; 2]) -> Option<PreparedFill> {
    let m = fill.transform;
    let r = flatten_ref(&fill.path, fill.rule, level).ok()?;
    let segments = match place_ref(&r, [m.m00, m.m01, m.m10, m.m11], t).ok()? {
        None => Vec::new(),
        Some(p) => segments_ref(&r, &vertices_ref(&r, &p)),
    };
    Some(PreparedFill {
        segments,
        rule: fill.rule,
    })
}

/// Each fill through [`prepare_second`] (`shifted` false) or
/// [`prepare_second_shifted`] (true) against the reference: where the
/// reference accepts the fill, the adapter's segments must equal its
/// segments in order; where it declines, the adapter's output must be
/// `spinext_core::prepare`'s.
pub fn check_adapter(fills: &[Fill], shifted: bool) -> Failures {
    let mut out = Vec::new();
    for (k, fill) in fills.iter().enumerate() {
        let t = if shifted { seeded_t(fill) } else { [0.0, 0.0] };
        let level = second_level(fill.transform);
        let got = if shifted {
            prepare_second_shifted(fill)
        } else {
            prepare_second(fill)
        };
        let want = match second_reference(fill, level, t) {
            Some(p) => Ok(p),
            None => spinext_core::prepare(fill),
        };
        if got != want {
            let n = |p: &Result<PreparedFill, Error>| match p {
                Ok(p) => format!("{} segments", p.segments.len()),
                Err(e) => format!("error {e:?}"),
            };
            out.push(format!(
                "fill {k} (level {level}, t {t:?}): adapter gave {}, want {}",
                n(&got),
                n(&want)
            ));
        }
    }
    out
}

// --------------------------------------------------------- mixed frames

/// The seeds of the mixed frames.
pub const MIXED_SEEDS: [u64; 12] = [
    0x016f_3301,
    0x016f_3302,
    0x016f_3303,
    0x016f_3304,
    0x016f_3305,
    0x016f_3306,
    0x016f_3307,
    0x016f_3308,
    0x016f_3309,
    0x016f_330a,
    0x016f_330b,
    0x016f_330c,
];

/// The surface of the mixed frames: not a multiple of any tile size.
pub const MIXED_SURFACE: SurfaceSize = SurfaceSize::new(61, 50);

/// The fills of one mixed frame.
pub const MIXED_FILLS: usize = 12;

/// A frame mixing fills prepared by R19 and by R19b.
#[derive(Clone, Debug)]
pub struct MixedFrame {
    /// The prepared fills; instance k names `RasterId(k)`.
    pub fills: Vec<PreparedFill>,
    /// Whether fill k was prepared by R19b.
    pub second: Vec<bool>,
    /// The frame, damaged over the whole surface.
    pub frame: Frame,
}

/// A seeded mixed frame on [`MIXED_SURFACE`]: [`MIXED_FILLS`] seeded
/// paths ([`random_path`]) under rotations, shears, reflections and
/// non-uniform scales with ‖M‖_F from 1/4 to 6, some far from their own
/// origin, each placed somewhere on the surface. Each fill is, at
/// random: R19 (the whole-pixel part of its placement as the instance's
/// offset); R19b at [`second_level`] with all of its placement in t;
/// R19b at a level above that (four times, or between ‖M‖_F and three
/// times it) with the fractional part in t and the whole part as the
/// offset; or R19b at half of ‖M‖_F, which G2 refuses, so that the fill
/// goes to R19 through [`prepare_second_at`]. Colours, opacities and
/// some clip rectangles are seeded too.
///
/// # Panics
///
/// If a fill fails to prepare by both rules.
pub fn mixed_frame(seed: u64) -> MixedFrame {
    let mut rng = Rng::new(seed);
    let size = MIXED_SURFACE;
    let mut frame = Frame::new(size, Color::new(20, 30, 40, 255));
    frame.damage = vec![Rect::of_surface(size)];
    let mut fills = Vec::new();
    let mut second = Vec::new();
    for k in 0..MIXED_FILLS {
        let f = rng.uniform(0.25, 6.0);
        let m = match rng.below(4) {
            0 => rotation(rng.uniform(0.0, core::f64::consts::TAU)),
            1 => [1.0, rng.uniform(-3.0, 3.0), 0.0, 1.0],
            2 => [1.0, 0.0, 0.0, -rng.uniform(0.2, 1.0)],
            _ => [rng.uniform(0.3, 1.0), 0.0, 0.0, rng.uniform(0.3, 1.0)],
        };
        let norm0 = frobenius(m);
        let m = m.map(|v| v * f / norm0);
        let norm = frobenius(m);
        let px = rng.uniform(3.0, 30.0);
        let centre = if rng.below(2) == 0 {
            [0.0, 0.0]
        } else {
            let far = rng.uniform(0.0, 12.0).exp2() / f;
            [rng.uniform(-far, far), rng.uniform(-far, far)]
        };
        let path = random_path(&mut rng, px / f, centre);
        let rule = if rng.below(2) == 0 {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        let at = [
            rng.uniform(0.0, f64::from(size.width)),
            rng.uniform(0.0, f64::from(size.height)),
        ];
        let mc = [
            (m[0] * centre[0]) + (m[1] * centre[1]),
            (m[2] * centre[0]) + (m[3] * centre[1]),
        ];
        let want = [at[0] - mc[0], at[1] - mc[1]];
        let whole = want.map(f64::floor);
        let frac = [want[0] - whole[0], want[1] - whole[1]];
        let fill = Fill {
            path,
            rule,
            transform: Transform::new(m[0], m[1], m[2], m[3]),
        };
        let before = adapter_counts().second;
        let (prepared, offset) = match rng.below(4) {
            0 => (spinext_core::prepare(&fill), whole),
            1 => (prepare_second_at(&fill, level_for(norm), want), [0.0, 0.0]),
            2 => {
                let s = if rng.below(2) == 0 {
                    4.0 * level_for(norm)
                } else {
                    norm * rng.uniform(1.0, 3.0)
                };
                (prepare_second_at(&fill, s.max(norm), frac), whole)
            }
            _ => (prepare_second_at(&fill, norm * 0.5, frac), whole),
        };
        let prepared = prepared.unwrap_or_else(|e| panic!("mixed frame {seed:#x} fill {k}: {e:?}"));
        second.push(adapter_counts().second > before);
        fills.push(prepared);
        let a = 64 + rng.below(192);
        let mut c = || rng.below(a + 1) as u8;
        let color = Color::new(c(), c(), c(), a as u8);
        let clip = if rng.below(4) == 0 {
            let x0 = rng.range(0, 40) as i32;
            let y0 = rng.range(0, 30) as i32;
            Rect::new(
                x0,
                y0,
                x0 + rng.range(5, 30) as i32,
                y0 + rng.range(5, 30) as i32,
            )
        } else {
            Rect::of_surface(size)
        };
        frame.instances.push(Instance {
            raster: RasterId(k as u32),
            dx: offset[0] as i32,
            dy: offset[1] as i32,
            color,
            opacity: (128 + rng.below(128)) as u8,
            clip,
            group: 0,
        });
    }
    MixedFrame {
        fills,
        second,
        frame,
    }
}

/// What [`check_mixed_frames`] compared.
#[derive(Clone, Debug, Default)]
pub struct MixedReport {
    /// Frames compared, each at tile sizes 4, 8 and 16.
    pub frames: usize,
    /// Fills prepared by R19b.
    pub second: usize,
    /// Fills prepared by R19, directly or after a refusal.
    pub first: usize,
    /// Frames whose reference rendering differs from the background
    /// somewhere.
    pub nonblank: usize,
    /// Raster values compared, P1's and P2's included.
    pub values: usize,
    /// The failures.
    pub failures: Failures,
}

/// Rasterizes every fill on `r`, releasing what it made on failure.
fn rasterize_each(r: &mut dyn Renderer, fills: &[PreparedFill]) -> Result<Vec<RasterId>, String> {
    let mut ids = Vec::new();
    for (k, fill) in fills.iter().enumerate() {
        match r.rasterize(fill) {
            Ok(id) => ids.push(id),
            Err(e) => {
                for id in ids {
                    let _ = r.release(id);
                }
                return Err(format!("{}: rasterizing fill {k}: {e}", r.name()));
            }
        }
    }
    Ok(ids)
}

/// The raster value of `fill` on `r`, releasing the raster.
fn value_once(r: &mut dyn Renderer, fill: &PreparedFill) -> Result<RasterValue, String> {
    let id = r.rasterize(fill).map_err(|e| format!("rasterize: {e}"))?;
    let v = r.raster_value(id).map_err(|e| format!("raster_value: {e}"));
    r.release(id).map_err(|e| format!("release: {e}"))?;
    v
}

/// The mixed frames of `seeds` ([`mixed_frame`]) on `r` against
/// `reference` (`cpu`), R46 and R47 items 2, 3, 4 and 8 for frames
/// mixing R19 and R19b fills: every fill's raster value equals the
/// reference's; each R19b fill with its segments shuffled (P1) has the
/// reference's value, and moved by whole pixels (P2) the reference's
/// value moved; and the frame rendered whole at tile sizes 4, 8 and 16
/// equals the reference's byte for byte.
pub fn check_mixed_frames(
    r: &mut dyn Renderer,
    reference: &mut dyn Renderer,
    seeds: &[u64],
) -> MixedReport {
    let mut out = MixedReport::default();
    for &seed in seeds {
        let mf = mixed_frame(seed);
        let mut rng = Rng::new(seed ^ 0x5eed);
        out.second += mf.second.iter().filter(|&&s| s).count();
        out.first += mf.second.iter().filter(|&&s| !s).count();
        let name = format!("mixed frame {seed:#x}");
        let ids = match rasterize_each(r, &mf.fills) {
            Ok(ids) => ids,
            Err(e) => {
                out.failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        let ref_ids = match rasterize_each(reference, &mf.fills) {
            Ok(ids) => ids,
            Err(e) => {
                out.failures.push(format!("{name}: {e}"));
                for id in ids {
                    let _ = r.release(id);
                }
                continue;
            }
        };
        for k in 0..mf.fills.len() {
            out.values += 1;
            let got = r.raster_value(ids[k]);
            let want = reference.raster_value(ref_ids[k]);
            let (Ok(got), Ok(want)) = (got, want) else {
                out.failures
                    .push(format!("{name} fill {k}: raster_value failed"));
                continue;
            };
            if got != want {
                out.failures.push(format!(
                    "{name} fill {k} (R19b {}): raster value differs from {}'s (R46, R47 item 2)",
                    mf.second[k],
                    reference.name()
                ));
            }
            if !mf.second[k] {
                continue;
            }
            let mut shuffled = mf.fills[k].clone();
            rng.shuffle(&mut shuffled.segments);
            let (dx, dy) = (rng.range(-37, 37) as i32, rng.range(-37, 37) as i32);
            let moved = PreparedFill {
                segments: mf.fills[k]
                    .segments
                    .iter()
                    .map(|s| s.translated_pixels(dx, dy))
                    .collect(),
                rule: mf.fills[k].rule,
            };
            for (rule, fill, expect) in [
                ("P1", shuffled, want.clone()),
                ("P2", moved, want.translated(dx, dy)),
            ] {
                out.values += 1;
                match value_once(r, &fill) {
                    Ok(v) if v == expect => {}
                    Ok(_) => out
                        .failures
                        .push(format!("{name} fill {k}: {rule} value differs")),
                    Err(e) => out.failures.push(format!("{name} fill {k}: {rule}: {e}")),
                }
            }
        }
        let frame = crate::fixtures::with_rasters(&mf.frame, &ids);
        let ref_frame = crate::fixtures::with_rasters(&mf.frame, &ref_ids);
        out.frames += 1;
        for tile in TileSize::ALL {
            let mut got = Target::new(frame.size);
            let mut want = Target::new(frame.size);
            let a = r.render(&frame, tile, &mut got);
            let b = reference.render(&ref_frame, tile, &mut want);
            if let Err(e) = a.and(b) {
                out.failures
                    .push(format!("{name} T{}: render failed: {e}", tile.pixels()));
                continue;
            }
            let cmp = compare_exact(&got, &want);
            if !cmp.equal() {
                out.failures.push(format!(
                    "{name} T{}: frame differs from {}'s (R46, R47 item 8): {cmp}",
                    tile.pixels(),
                    reference.name()
                ));
            }
            if tile == TileSize::T4
                && want.as_bytes() != Target::filled(frame.size, frame.background).as_bytes()
            {
                out.nonblank += 1;
            }
        }
        for id in ids {
            if let Err(e) = r.release(id) {
                out.failures.push(format!("{name}: release: {e}"));
            }
        }
        for id in ref_ids {
            let _ = reference.release(id);
        }
    }
    out
}

// ------------------------------------------------------------ the corpus

/// The corpus manifest's scenes ([`goldens::corpus_scene`]), or `None`
/// when the corpus is absent. A manifest entry that does not load is an
/// error naming it.
pub fn corpus_scenes() -> Option<Result<Vec<GoldenScene>, String>> {
    let dir = crate::corpus::corpus_tests_dir();
    if !dir.is_dir() {
        return None;
    }
    Some((|| {
        let entries = goldens::corpus_entries().map_err(|e| format!("corpus manifest: {e}"))?;
        entries
            .iter()
            .map(|rel| goldens::corpus_scene(&dir, rel).map_err(|e| format!("corpus/{rel}: {e}")))
            .collect()
    })())
}

/// Every fill of every corpus scene through [`prepare_second`]: the
/// number of scenes, and how the fills were prepared. `None` when the
/// corpus is absent.
pub fn corpus_counts() -> Option<Result<(usize, AdapterCounts), String>> {
    Some(corpus_scenes()?.map(|scenes| {
        let saved = take_adapter_counts();
        for scene in &scenes {
            if let goldens::Content::Scene(desc) = &scene.content {
                for fill in desc.fills.values() {
                    let _ = prepare_second(fill);
                }
            }
        }
        let counts = take_adapter_counts();
        COUNTS.with(|c| *c.borrow_mut() = saved);
        (scenes.len(), counts)
    }))
}

/// What [`check_corpus_second`] compared.
#[derive(Clone, Debug, Default)]
pub struct CorpusReport {
    /// The corpus was absent: nothing compared.
    pub absent: bool,
    /// Scenes compared, each at tile sizes 4, 8 and 16.
    pub scenes: usize,
    /// How the reference's renders prepared the fills.
    pub counts: AdapterCounts,
    /// The failures.
    pub failures: Failures,
}

/// The corpus under R19b: every corpus scene's fills prepared by
/// [`prepare_second`], rendered whole by `r` and by `reference` (`cpu`)
/// at tile sizes 4, 8 and 16 ([`goldens::render_scene`]); every render
/// equals the reference's byte for byte. resvg is not compared and
/// `corpus-exceptions.txt` is not read.
pub fn check_corpus_second(r: &mut dyn Renderer, reference: &mut dyn Renderer) -> CorpusReport {
    let mut out = CorpusReport::default();
    let scenes = match corpus_scenes() {
        None => {
            out.absent = true;
            return out;
        }
        Some(Err(e)) => {
            out.failures.push(e);
            return out;
        }
        Some(Ok(s)) => s,
    };
    let saved = take_adapter_counts();
    for scene in &scenes {
        out.scenes += 1;
        let before = take_adapter_counts();
        let want = goldens::render_scene(prepare_second, reference, scene);
        let counted = take_adapter_counts();
        out.counts.add(&counted);
        COUNTS.with(|c| *c.borrow_mut() = before);
        let got = goldens::render_scene(prepare_second, r, scene);
        match (got, want) {
            (Ok(got), Ok(want)) => {
                for ((tile, a), (_, b)) in got.iter().zip(&want) {
                    let cmp = compare_exact(a, b);
                    if !cmp.equal() {
                        out.failures.push(format!(
                            "{} T{}: differs from {}'s: {cmp}",
                            scene.name,
                            tile.pixels(),
                            reference.name()
                        ));
                    }
                }
            }
            (got, want) => out.failures.push(format!(
                "{}: {} {:?}, {} {:?}",
                scene.name,
                r.name(),
                got.err(),
                reference.name(),
                want.err()
            )),
        }
    }
    COUNTS.with(|c| *c.borrow_mut() = saved);
    out
}

// ---------------------------------------------------------- goldens-flat

/// The environment variable that [`write_goldens_flat`]'s caller requires:
/// `SPINEXT_WRITE_GOLDENS_FLAT`.
pub const WRITE_GOLDENS_FLAT_VAR: &str = "SPINEXT_WRITE_GOLDENS_FLAT";

/// `goldens/goldens-flat.txt`.
pub fn goldens_flat_path() -> std::path::PathBuf {
    goldens::goldens_dir().join("goldens-flat.txt")
}

const GOLDENS_FLAT_HEADER: &str = concat!(
    "# Spinext goldens under R19b: cpu's whole-frame renderings of the golden\n",
    "# scenes, fills prepared by spinext-testkit src/flat.rs prepare_second.\n",
    "# name WxH fnv1a64-of-target-bytes\n",
    "# Written by\n",
    "#   SPINEXT_WRITE_GOLDENS_FLAT=1 cargo test --offline -p spinext-cpu --test flat",
    " write_goldens_flat -- --ignored\n",
);

/// The golden scenes under R19b: [`goldens::builtin_scenes`] (their
/// scene descriptions prepared by [`prepare_second`]; the fixtures'
/// prepared fills as they are), then every corpus scene when the corpus
/// is present.
fn flat_scenes() -> Result<(Vec<GoldenScene>, bool), String> {
    let mut scenes = goldens::builtin_scenes();
    let present = match corpus_scenes() {
        None => false,
        Some(c) => {
            scenes.extend(c?);
            true
        }
    };
    Ok((scenes, present))
}

/// Renders one scene through [`prepare_second`] and requires tile sizes
/// 4, 8 and 16 to agree: its golden line.
fn flat_golden(r: &mut dyn Renderer, scene: &GoldenScene) -> Result<[Golden; 3], String> {
    let renders = goldens::render_scene(prepare_second, r, scene)
        .map_err(|e| format!("{}: {e}", scene.name))?;
    Ok(renders.map(|(_, target)| Golden {
        name: scene.name.clone(),
        size: target.size(),
        hash: goldens::fnv1a64(target.as_bytes()),
    }))
}

/// The text of `goldens-flat.txt` as `r` renders it. Needs the corpus.
/// Every scene's renders at tile sizes 4, 8 and 16 must agree.
pub fn goldens_flat_text(r: &mut dyn Renderer) -> Result<String, String> {
    let (scenes, present) = flat_scenes()?;
    if !present {
        return Err(format!(
            "resvg corpus absent; {}",
            crate::corpus::FETCH_HINT
        ));
    }
    let mut lines = Vec::new();
    let mut problems = Vec::new();
    for scene in &scenes {
        match flat_golden(r, scene) {
            Ok([a, b, c]) if a == b && a == c => lines.push(a),
            Ok(_) => problems.push(format!("{}: tile sizes disagree", scene.name)),
            Err(e) => problems.push(e),
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    lines.sort_by(|a, b| a.name.cmp(&b.name));
    let mut text = String::from(GOLDENS_FLAT_HEADER);
    for g in lines {
        text.push_str(&g.to_string());
        text.push('\n');
    }
    Ok(text)
}

/// Writes `goldens-flat.txt` from `r` (`cpu`). Its callers check
/// [`WRITE_GOLDENS_FLAT_VAR`].
pub fn write_goldens_flat(r: &mut dyn Renderer) -> Result<std::path::PathBuf, String> {
    let text = goldens_flat_text(r)?;
    let path = goldens_flat_path();
    std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(path)
}

/// What [`check_goldens_flat`] compared.
#[derive(Clone, Debug, Default)]
pub struct GoldensFlatReport {
    /// Scenes compared, each at tile sizes 4, 8 and 16.
    pub cases: usize,
    /// The corpus scenes were among them.
    pub corpus: bool,
    /// Goldens in the file.
    pub goldens: usize,
    /// The failures.
    pub failures: Failures,
}

/// `r`'s whole-frame renderings of the golden scenes through
/// [`prepare_second`], at tile sizes 4, 8 and 16, against
/// `goldens-flat.txt`. Without the corpus only the builtin scenes are
/// compared, unless [`crate::conformance::corpus_required`], when the
/// absence is a failure. With it, every golden must have a scene.
pub fn check_goldens_flat(r: &mut dyn Renderer) -> GoldensFlatReport {
    let mut out = GoldensFlatReport::default();
    let list = std::fs::read_to_string(goldens_flat_path())
        .map_err(|e| e.to_string())
        .and_then(|t| goldens::parse_list(&t).map_err(|e| e.to_string()));
    let list: BTreeMap<String, Golden> = match list {
        Ok(l) => l.into_iter().map(|g| (g.name.clone(), g)).collect(),
        Err(e) => {
            out.failures.push(format!("goldens-flat.txt: {e}"));
            return out;
        }
    };
    out.goldens = list.len();
    let (scenes, present) = match flat_scenes() {
        Ok(s) => s,
        Err(e) => {
            out.failures.push(e);
            return out;
        }
    };
    out.corpus = present;
    if !present && crate::conformance::corpus_required() {
        out.failures
            .push("the corpus is absent and required".to_owned());
    }
    let mut seen = BTreeSet::new();
    for scene in &scenes {
        out.cases += 1;
        seen.insert(scene.name.clone());
        let Some(golden) = list.get(&scene.name) else {
            out.failures.push(format!("{}: no golden", scene.name));
            continue;
        };
        match flat_golden(r, scene) {
            Ok(renders) => {
                for (g, tile) in renders.iter().zip(TileSize::ALL) {
                    if g != golden {
                        out.failures.push(format!(
                            "{} at T{}: {g}, golden {golden}",
                            scene.name,
                            tile.pixels()
                        ));
                    }
                }
            }
            Err(e) => out.failures.push(e),
        }
    }
    if present {
        for name in list.keys().filter(|n| !seen.contains(*n)) {
            out.failures.push(format!("{name}: a golden with no scene"));
        }
    }
    out
}

// ------------------------------------------------- the checks under R19b

/// The conformance checks that take a [`crate::PrepareFn`], run with
/// `prepare` (one of the adapters) on `r`: check 7 (R36) when `r36` is
/// set, check 11 (sequences) and check 14 (clipped frames). Check 12
/// compares with resvg and is replaced under R19b by
/// [`check_corpus_second`]; check 1 pins R19 and is not run. Returns the
/// report and how `prepare` prepared the fills meanwhile.
///
/// Check 7 runs only with t = (0, 0) ([`prepare_second`]): its oracle
/// takes the original polygon to be the fill's path under its transform,
/// which is R19b's original polygon (S_x / 2^39, S_y / 2^39) only when t
/// is zero; with [`prepare_second_shifted`] every polygon is moved by
/// its t and the check fails, rightly, at most pixels an edge crosses.
pub fn run_r19b_checks(
    prepare: crate::PrepareFn,
    r: &mut dyn Renderer,
    r36: bool,
) -> (crate::conformance::Report, AdapterCounts) {
    use crate::conformance as c;
    let saved = take_adapter_counts();
    let mut report = c::Report::default();
    if r36 {
        report.merge(c::check_r36_accuracy(prepare, r));
    }
    report.merge(c::check_sequences(prepare, r));
    report.merge(c::check_clipped_frames(prepare, r));
    let counts = take_adapter_counts();
    COUNTS.with(|c| *c.borrow_mut() = saved);
    (report, counts)
}

/// Requires [`run_r19b_checks`]'s result clean: checks 11 and 14 (and 7
/// when `r36`) each ran cases with no failures, and R19b prepared fills.
#[track_caller]
pub fn assert_r19b_checks(
    what: &str,
    result: &(crate::conformance::Report, AdapterCounts),
    r36: bool,
) {
    use crate::conformance::Check;
    let (report, counts) = result;
    let checks: &[Check] = if r36 {
        &[Check::R36Accuracy, Check::Sequences, Check::ClippedFrames]
    } else {
        &[Check::Sequences, Check::ClippedFrames]
    };
    for &check in checks {
        let s = report
            .summary(check)
            .unwrap_or_else(|| panic!("{what}: {check:?} did not report\n{report}"));
        assert!(
            s.cases > 0 && !s.skipped,
            "{what}: {check:?} ran no cases\n{report}"
        );
    }
    assert!(report.is_ok(), "{what}: failures\n{report}");
    assert!(
        counts.second > 0,
        "{what}: R19b prepared nothing: {counts:?}"
    );
}

/// Requires `failures` empty, showing the first few.
#[track_caller]
pub fn assert_no_failures(what: &str, failures: &Failures) {
    assert!(
        failures.is_empty(),
        "{what}: {} failures:\n{}",
        failures.len(),
        failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Requires a clean [`check_mixed_frames`] report with both preparations
/// present and frames that are not blank.
#[track_caller]
pub fn assert_mixed_clean(what: &str, m: &MixedReport) {
    assert_no_failures(what, &m.failures);
    assert_eq!(m.frames, MIXED_SEEDS.len(), "{what}: frames");
    assert!(
        m.second > 0 && m.first > 0,
        "{what}: R19b {} and R19 {} fills",
        m.second,
        m.first
    );
    assert_eq!(m.nonblank, m.frames, "{what}: a blank frame");
}

/// Requires a clean [`check_corpus_second`] report: the corpus present
/// unless not required, every scene compared, R19b used.
#[track_caller]
pub fn assert_corpus_clean(what: &str, c: &CorpusReport) {
    if c.absent {
        assert!(
            !crate::conformance::corpus_required(),
            "{what}: the corpus is absent and required"
        );
        eprintln!("SKIPPED: {what}: resvg corpus absent");
        return;
    }
    assert_no_failures(what, &c.failures);
    assert!(c.scenes > 0, "{what}: no scene");
    assert!(c.counts.second > 0, "{what}: R19b prepared nothing");
}

/// Requires a clean [`check_goldens_flat`] report that compared every
/// golden when the corpus was present, else every builtin scene.
#[track_caller]
pub fn assert_goldens_flat_clean(what: &str, g: &GoldensFlatReport) {
    assert_no_failures(what, &g.failures);
    assert!(g.cases > 0, "{what}: nothing compared");
    if g.corpus {
        assert_eq!(g.cases, g.goldens, "{what}: every golden compared");
    } else {
        assert_eq!(
            g.cases,
            goldens::builtin_scenes().len(),
            "{what}: every builtin golden compared"
        );
    }
}
