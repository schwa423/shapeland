// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g1-t, core (g1): `validate_flat`, `place_figures` and
//! `validate_placed` ("The API", "What lives on the GPU" item "Upload
//! checks", "The per-frame work" item 1, "Testing plan" item "By hand").
//!
//! Every test is ignored until step g1 implements the functions
//! (`#[ignore = "g1"]`). `place` and `flatten` keep their own tests
//! (`src/flat.rs`, `tests/flatten.rs`), untouched.
//!
//! Not written here, because design/017 does not name the fields of
//! `FlatFigures` (n, the stored box, L_x, L_y) or of `PlacedBounds` (the
//! corner box, P, I): the figures, P and I by hand, and the bounds as
//! inequalities against actual counts. Each test below uses only the
//! functions' signatures and `Error`'s variants.
//!
//! Each test's comment names the mutation it is meant to catch.

use spinext_core::flat::{place_figures, validate_flat, validate_placed};
use spinext_core::{Error, FillRule, FlatPath, Path, Placed, Transform, flatten, place};
use spinext_testkit::flat::{by_hand_inputs, clamp_inputs, generated_inputs, square_9_10};

/// 2^20, the largest |X| or |Y| a prepared vertex may have (R7, R20).
const LIMIT: i32 = 1 << 20;

/// k (R19b G5).
const K: u32 = 39;

/// A = 2^k·I, C = 0: each vertex is its stored point.
const UNIT: Placed = Placed {
    a: [1 << K, 0, 0, 1 << K],
    c: [0, 0],
};

/// A `FlatPath` with these points and ends and every other field valid:
/// level 1, a box and h that are not 0, e = 0, Q the largest |q| on each
/// axis. `validate_flat` does not relate the box, origin and h to the
/// points, so these need not match them.
fn flat_of(points: Vec<[i32; 2]>, ends: Vec<u32>) -> FlatPath {
    let q = |i: usize| {
        points
            .iter()
            .map(|p| p[i].unsigned_abs())
            .max()
            .unwrap_or(0)
    };
    FlatPath {
        rule: FillRule::NonZero,
        level: 1.0,
        bbox: [-1.0, 1.0, -1.0, 1.0],
        origin: [0.0, 0.0],
        half_extent: 1.0,
        exp: 0,
        q_max: [q(0), q(1)],
        points,
        subpath_ends: ends,
    }
}

/// A valid four-point path, one subpath.
fn base() -> FlatPath {
    flat_of(vec![[0, 0], [10, 0], [10, 7], [0, 7]], vec![4])
}

/// The by-hand paths of the testing plan that `flatten` gives: the square
/// of example 9.10 (levels 1 and 4); the empty path; one `MoveTo` (n = 0,
/// not empty); a single-vertex subpath between two others; an
/// all-horizontal fill; a zero-length segment.
fn by_hand_flats() -> Vec<(&'static str, FlatPath)> {
    let mut out = Vec::new();
    let mut push = |name, path: &Path, level| {
        let f = flatten(path, FillRule::NonZero, level).expect("the by-hand paths flatten");
        out.push((name, f));
    };
    push("square 9.10 level 1", &square_9_10(), 1.0);
    push("square 9.10 level 4", &square_9_10(), 4.0);
    push("empty", &Path::new(), 1.0);
    let mut p = Path::new();
    p.move_to(3.0, 4.0);
    push("one MoveTo", &p, 1.0);
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(4.0, 0.0)
        .line_to(0.0, 3.0)
        .move_to(9.0, 9.0)
        .move_to(5.0, 5.0)
        .line_to(8.0, 5.0)
        .line_to(5.0, 8.0);
    push("single-vertex subpath between two others", &p, 2.0);
    let mut p = Path::new();
    p.move_to(0.0, 1.0).line_to(5.0, 1.0).line_to(9.0, 1.0);
    push("all horizontal", &p, 1.0);
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(3.0, 0.0)
        .line_to(3.0, 0.0)
        .line_to(0.0, 3.0)
        .close();
    push("zero-length segment", &p, 1.0);
    out
}

/// Every placement of `inputs` whose path flattens, with its outcome
/// under `place`: (name, flat path, M, t).
fn placements(
    inputs: &[spinext_testkit::flat::FlatInput],
) -> Vec<(String, FlatPath, Transform, [f64; 2])> {
    let mut out = Vec::new();
    for input in inputs {
        let Ok(flat) = flatten(&input.path, input.rule, input.level) else {
            continue;
        };
        for (k, &(m, t)) in input.placements.iter().enumerate() {
            out.push((
                format!("{} placement {k}", input.name),
                flat.clone(),
                Transform::new(m[0], m[1], m[2], m[3]),
                t,
            ));
        }
    }
    out
}

/// `flatten`'s output passes `validate_flat`: the by-hand paths and the
/// paths of design/016's by-hand, clamp and generated inputs.
///
/// Mutations caught: requiring the last end to equal the point count
/// when both are empty (the empty path fails); rejecting n = 0 (one
/// `MoveTo` fails); the Q check with < for ≤ (any path whose largest |q|
/// is its Q fails); a single-vertex subpath counted as a segment, so that
/// the subpath ends check fails on the path that has one.
#[test]
#[ignore = "g1"]
fn flatten_output_passes() {
    for (name, f) in by_hand_flats() {
        assert!(validate_flat(&f).is_ok(), "{name}");
    }
    let mut inputs = by_hand_inputs();
    inputs.extend(clamp_inputs());
    inputs.extend(generated_inputs(0x017_0001, 400));
    let mut checked = 0;
    for input in &inputs {
        if let Ok(f) = flatten(&input.path, input.rule, input.level) {
            assert!(validate_flat(&f).is_ok(), "{}", input.name);
            checked += 1;
        }
    }
    assert!(checked > 300, "only {checked} inputs flattened");
}

/// Each `InvalidFlatPath` case of the upload checks, each on a path valid
/// but for the one field: subpath ends decreasing, an end past the point
/// count, the last end short of it, no end for some points; a |q| past
/// 2^29 (with Q raised to it), a |q| past Q on either axis, q = i32::MIN;
/// the level 0, −0, negative, NaN, +∞; e at −989 and 932; e not 0 with
/// h = 0; n = 2^20 + 1.
///
/// Mutations caught: skipping any one check (its case passes); the |q|
/// check by `abs` of an `i32` (q = i32::MIN overflows, or wraps and
/// passes); the e range one wider on either side; n compared with < 2^20
/// + 1 counted with the single-vertex subpaths.
#[test]
#[ignore = "g1"]
fn each_invalid_flat_path_case() {
    for (name, f) in invalid_flats() {
        assert_eq!(
            validate_flat(&f).err(),
            Some(Error::InvalidFlatPath),
            "{name}"
        );
    }
}

/// The invalid cases of [`each_invalid_flat_path_case`].
fn invalid_flats() -> Vec<(&'static str, FlatPath)> {
    let mut out = Vec::new();
    let pts = || vec![[0, 0], [10, 0], [10, 7], [0, 7]];
    out.push(("ends decreasing", flat_of(pts(), vec![3, 1, 4])));
    out.push(("an end past the points", flat_of(pts(), vec![5])));
    out.push(("an inner end past the points", flat_of(pts(), vec![6, 4])));
    out.push(("last end short of the points", flat_of(pts(), vec![3])));
    out.push(("no end for the points", flat_of(pts(), vec![])));

    let big = (1 << 29) + 1;
    out.push((
        "q_x past 2^29",
        flat_of(vec![[0, 0], [big, 0], [0, 1]], vec![3]),
    ));
    out.push((
        "q_y past 2^29",
        flat_of(vec![[0, 0], [0, -big], [1, 0]], vec![3]),
    ));
    let mut f = base();
    f.q_max[0] -= 1;
    out.push(("q_x past Q_x", f));
    let mut f = base();
    f.q_max[1] -= 1;
    out.push(("q_y past Q_y", f));
    let mut f = flat_of(vec![[0, 0], [i32::MIN, 0], [0, 1]], vec![3]);
    f.q_max = [u32::MAX, 1];
    out.push(("q_x = i32::MIN", f));

    for (name, level) in [
        ("level 0", 0.0),
        ("level -0", -0.0),
        ("level negative", -1.0),
        ("level NaN", f64::NAN),
        ("level +inf", f64::INFINITY),
    ] {
        let mut f = base();
        f.level = level;
        out.push((name, f));
    }

    let mut f = base();
    f.exp = -989;
    f.half_extent = 2f64.powi(-961);
    out.push(("e = -989", f));
    let mut f = base();
    f.exp = 932;
    f.half_extent = 2f64.powi(961);
    out.push(("e = 932", f));
    let mut f = base();
    f.half_extent = 0.0;
    f.exp = 1;
    out.push(("e = 1 with h = 0", f));

    // n = 2^20 + 1 in one subpath, every point within Q.
    let n = (1usize << 20) + 1;
    let points: Vec<[i32; 2]> = (0..n)
        .map(|i| [(i % 1000) as i32, (i / 1000) as i32])
        .collect();
    out.push(("n = 2^20 + 1", flat_of(points, vec![n as u32])));
    out
}

/// The extremes the upload checks admit: e = −988 and 931 (h nonzero);
/// |q| = 2^29 = Q on both axes and both signs; n = 2^20 exactly; equal
/// subpath ends (an empty subpath) and single-vertex subpaths.
///
/// Mutations caught: the e range one narrower on either side; the 2^29
/// check with < for ≤; n checked with < 2^20; subpath ends required to
/// increase strictly.
#[test]
#[ignore = "g1"]
fn the_extremes_pass() {
    let mut cases = Vec::new();
    let mut f = base();
    f.exp = -988;
    f.half_extent = 2f64.powi(-960);
    cases.push(("e = -988", f));
    let mut f = base();
    f.exp = 931;
    f.half_extent = 2f64.powi(960) * (1.0 - f64::EPSILON / 2.0);
    cases.push(("e = 931", f));
    let q = 1 << 29;
    cases.push((
        "|q| = 2^29 = Q",
        flat_of(vec![[q, -q], [-q, q], [q, q], [-q, -q]], vec![4]),
    ));
    let n = 1usize << 20;
    let points: Vec<[i32; 2]> = (0..n)
        .map(|i| [(i % 1000) as i32, (i / 1000) as i32])
        .collect();
    cases.push(("n = 2^20", flat_of(points, vec![n as u32])));
    cases.push((
        "equal ends and single-vertex subpaths",
        flat_of(
            vec![[5, 5], [0, 0], [4, 0], [0, 3], [9, 9]],
            vec![1, 1, 4, 4, 5],
        ),
    ));
    for (name, f) in cases {
        assert!(validate_flat(&f).is_ok(), "{name}");
    }
}

/// `place_figures` on `validate_flat`'s figures equals `place` on the
/// path, outcome for outcome (`Ok` bits or the same error), on design/016's
/// by-hand, clamp and generated inputs; and on the empty path (G1 only)
/// and one `MoveTo` (n = 0, not empty: G2 to G7 run).
///
/// Mutations caught: `place_figures` testing n = 0 for the early return
/// (one `MoveTo` under a norm past its level gives `Ok` zeros instead of
/// `Refused(Level)`); any check of G1 to G7 reordered or dropped; a
/// figure (box, origin, h, e, Q) not carried from the path.
#[test]
#[ignore = "g1"]
fn place_figures_equals_place() {
    let mut inputs = by_hand_inputs();
    inputs.extend(clamp_inputs());
    inputs.extend(generated_inputs(0x017_0002, 400));
    let mut cases = placements(&inputs);
    let mut p = Path::new();
    p.move_to(3.0, 4.0);
    let one = flatten(&p, FillRule::NonZero, 1.0).expect("one MoveTo flattens");
    let far = Transform::new(4.0, 0.0, 0.0, 4.0);
    assert!(
        place(&one, far, [0.0, 0.0]).is_err(),
        "G2 refuses one MoveTo"
    );
    cases.push((
        "one MoveTo past its level".into(),
        one.clone(),
        far,
        [0.0, 0.0],
    ));
    cases.push(("one MoveTo".into(), one, Transform::IDENTITY, [0.25, 0.5]));
    let empty = flatten(&Path::new(), FillRule::NonZero, 1.0).expect("empty flattens");
    let huge = Transform::new(1e300, 0.0, 0.0, 1e300);
    cases.push(("empty, huge M".into(), empty.clone(), huge, [1e300, 0.0]));
    cases.push(("empty, NaN t".into(), empty, huge, [f64::NAN, 0.0]));
    let (mut ok, mut err) = (0, 0);
    for (name, flat, m, t) in &cases {
        let figures = validate_flat(flat).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let want = place(flat, *m, *t);
        let got = place_figures(&figures, *m, *t);
        assert_eq!(got, want, "{name}");
        if want.is_ok() { ok += 1 } else { err += 1 }
    }
    assert!(
        ok > 500 && err > 100,
        "{ok} placed, {err} refused or failed"
    );
}

/// A `Placed` from `place` passes `validate_placed` (design/017 argues it
/// [I]; this checks the argument) on the by-hand flats under M = I/2
/// and fractional t, the square of example 9.10 at t = (0.25, 0) and
/// (1/64, 0), and design/016's generated inputs.
///
/// Mutations caught: the corner box from the box of Q (±Q_x, ±Q_y)
/// instead of the stored points' box (generated paths far from their
/// origin fail the range); the G6 check with ≥ 2^62 for ≥ 2^63.
#[test]
#[ignore = "g1"]
fn placed_from_place_passes() {
    let square = flatten(&square_9_10(), FillRule::NonZero, 2.0).expect("flattens");
    let fig = validate_flat(&square).expect("valid");
    for t in [[0.25, 0.0], [1.0 / 64.0, 0.0]] {
        let p = place(&square, Transform::IDENTITY, t).expect("places");
        assert!(validate_placed(&fig, &p).is_ok(), "square at t = {t:?}");
    }
    for (name, f) in by_hand_flats() {
        let fig = validate_flat(&f).expect("valid");
        let half = Transform::new(0.5, 0.0, 0.0, 0.5);
        let p = place(&f, half, [0.375, 0.75]).expect("places");
        assert!(validate_placed(&fig, &p).is_ok(), "{name}");
    }
    let mut checked = 0;
    for (name, flat, m, t) in placements(&generated_inputs(0x017_0003, 400)) {
        if let Ok(p) = place(&flat, m, t) {
            let fig = validate_flat(&flat).expect("valid");
            assert!(validate_placed(&fig, &p).is_ok(), "{name}");
            checked += 1;
        }
    }
    assert!(checked > 500, "only {checked} placed");
}

/// The corner box's range: a corner vertex at ±2^20 on either axis
/// passes, one past it fails with `PlacedOutOfRange`; and a corner of the
/// stored box past 2^20 fails though every stored point's vertex is
/// within it (the diamond of vertices ±2^20 under X = x + y, whose box
/// corner (2^20, 2^20) goes to 2^21).
///
/// Mutations caught: the range with < for ≤ 2^20 (the 2^20 cases fail);
/// the check skipped, or on one axis only; the corner box replaced by the
/// stored points' own vertices (the diamond passes).
#[test]
#[ignore = "g1"]
fn corner_box_range() {
    let tri = |a: [i32; 2]| flat_of(vec![[0, 0], a, [a[0] / 2, a[1] / 2 + 1]], vec![3]);
    for (name, f, ok) in [
        ("X = 2^20", tri([LIMIT, 0]), true),
        ("X = 2^20 + 1", tri([LIMIT + 1, 0]), false),
        ("X = -2^20", tri([-LIMIT, 0]), true),
        ("X = -2^20 - 1", tri([-LIMIT - 1, 0]), false),
        (
            "Y = 2^20",
            flat_of(vec![[0, 0], [1, LIMIT], [0, 1]], vec![3]),
            true,
        ),
        (
            "Y = 2^20 + 1",
            flat_of(vec![[0, 0], [1, LIMIT + 1], [0, 1]], vec![3]),
            false,
        ),
        (
            "Y = -2^20",
            flat_of(vec![[0, 0], [1, -LIMIT], [0, 1]], vec![3]),
            true,
        ),
        (
            "Y = -2^20 - 1",
            flat_of(vec![[0, 0], [1, -LIMIT - 1], [0, 1]], vec![3]),
            false,
        ),
    ] {
        let fig = validate_flat(&f).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = validate_placed(&fig, &UNIT).err();
        let want = if ok {
            None
        } else {
            Some(Error::PlacedOutOfRange)
        };
        assert_eq!(got, want, "{name}");
    }
    let h = LIMIT / 2;
    let diamond = flat_of(
        vec![[2 * h, 0], [0, 2 * h], [-2 * h, 0], [0, -2 * h]],
        vec![4],
    );
    let sum = Placed {
        a: [1 << K, 1 << K, 0, 1 << K],
        c: [0, 0],
    };
    // Every stored point's vertex is within 2^20.
    for q in &diamond.points {
        let v = spinext_core::transform_point(&sum, *q);
        assert!(v[0].abs() <= LIMIT && v[1].abs() <= LIMIT, "{q:?} -> {v:?}");
    }
    let fig = validate_flat(&diamond).expect("valid");
    assert_eq!(
        validate_placed(&fig, &sum).err(),
        Some(Error::PlacedOutOfRange),
        "the diamond's box corner (2^20, 2^20) goes to X = 2^21"
    );
}

/// G6's row check, exactly: each row's |A_i0|·Q_x + |A_i1|·Q_y + |C_i| +
/// 2^38 at 2^63 − 1 passes and at 2^63 fails with `PlacedOutOfRange`, on
/// both rows, through each of A_i0, A_i1 and C_i, with negative entries.
/// Q is 2^29 on the axis that carries the row, past the stored points,
/// so that every vertex stays near 0 and only G6 decides.
///
/// Mutations caught: `validate_placed` skipping G6; G6 with > for ≥, or
/// without the 2^38 term, or without `abs`; G6 computed in i64 (it
/// overflows); Q_x and Q_y swapped.
#[test]
#[ignore = "g1"]
fn g6_row_check_exactly() {
    let q = 1i64 << 29;
    // a·2^29 = 2^63 − 2^38 − 2^29: with |C| = 2^29 − 1 the row is 2^63 − 1.
    let a_pass = (1i64 << 34) - (1 << 9) - 1;
    // a·2^29 = 2^63 − 2^38: with C = 0 the row is 2^63.
    let a_fail = (1i64 << 34) - (1 << 9);
    let c_pass = q - 1;
    for axis in 0..2 {
        // Q on `axis` is 2^29; the stored points stay within 1.
        let mut f = flat_of(vec![[0, 0], [1, 0], [1, 1], [0, 1]], vec![4]);
        f.q_max = [1, 1];
        f.q_max[axis] = 1 << 29;
        let fig = validate_flat(&f).expect("valid");
        for row in 0..2 {
            for (name, entry, c, ok) in [
                ("2^63 - 1 through A", a_pass, c_pass, true),
                ("2^63 - 1, negative", -a_pass, -c_pass, true),
                ("2^63 through A", a_fail, 0, false),
                ("2^63 through A, negative", -a_fail, 0, false),
                ("2^63 through C", a_pass, c_pass + 1, false),
                ("2^63 through C, negative", a_pass, -(c_pass + 1), false),
            ] {
                // Row `row` carries the entry on column `axis`; the other
                // row is the identity times 2^k on Q ≤ 1 there.
                let mut a = [0i64; 4];
                a[2 * (1 - row) + (1 - axis)] = 1 << K;
                a[2 * row + axis] = entry;
                let mut cc = [0i64; 2];
                cc[row] = c;
                let p = Placed { a, c: cc };
                let got = validate_placed(&fig, &p).err();
                let want = if ok {
                    None
                } else {
                    Some(Error::PlacedOutOfRange)
                };
                assert_eq!(got, want, "Q on axis {axis}, row {row}: {name}");
            }
        }
    }
}

/// For the empty path and for n = 0 (one `MoveTo`; single-vertex subpaths
/// only) `validate_placed` checks nothing: a `Placed` that fails G6 and
/// the range passes.
///
/// Mutations caught: `validate_placed` checking G6 or the corner box when
/// n = 0 (the one-`MoveTo` case fails); its early return on `empty` only.
#[test]
#[ignore = "g1"]
fn nothing_to_check_without_segments() {
    let worst = Placed {
        a: [i64::MAX; 4],
        c: [i64::MAX; 2],
    };
    let mut p = Path::new();
    p.move_to(3.0, 4.0);
    let mut cases = vec![
        (
            "empty",
            flatten(&Path::new(), FillRule::NonZero, 1.0).expect("flattens"),
        ),
        (
            "one MoveTo",
            flatten(&p, FillRule::NonZero, 1.0).expect("flattens"),
        ),
    ];
    let mut f = flat_of(vec![[0, 0], [5, 5], [-9, 9]], vec![1, 2, 3]);
    f.q_max = [1 << 29, 1 << 29];
    cases.push(("single-vertex subpaths", f));
    for (name, f) in cases {
        let fig = validate_flat(&f).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(validate_placed(&fig, &worst).is_ok(), "{name}");
    }
}
