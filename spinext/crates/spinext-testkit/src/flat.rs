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
