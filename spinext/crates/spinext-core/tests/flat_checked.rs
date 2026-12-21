// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h2-t, core (h2): the witnesses of section 3
//! ("Validation done twice"), `CheckedFlat` and `CheckedPlaced`.
//!
//! - `checked_flat_equals_validate_flat`: `CheckedFlat::new` gives
//!   `validate_flat`'s outcome, path and figures or the same error, over
//!   `flatten`'s output on design/016's by-hand, clamp and generated
//!   inputs, the extremes `validate_flat` admits, and each invalid case
//!   of `flat_validate.rs` (copied here; that file is not edited).
//! - `checked_flat_figures_by_hand`: a four-point path's figures.
//! - `checked_placed_equals_validate_placed`: `CheckedPlaced::new` gives
//!   `validate_placed`'s outcome, the placement and its bounds or the
//!   same error, over `place`'s output on the same inputs, those
//!   placements moved out of range, and the range and G6 cases of
//!   `flat_validate.rs`.
//! - `checked_placed_bounds_by_hand`: a four-point path's bounds under
//!   three placements.
//! - `fits_*`: `fits` true on the witness's own figures; false when any
//!   one of `segments`, `q_max[0]`, `q_max[1]`, `stored_box[0..4]`, `lx`,
//!   `ly` is changed alone (up or down by one); true when a field
//!   `validate_placed` does not read is changed.
//!
//! Every test needs h2's constructors and is ignored until then
//! (`#[ignore = "h2"]`).
//!
//! Each test's comment names the mutation it is meant to catch.

use spinext_core::flat::{
    CheckedFlat, CheckedPlaced, FlatFigures, PlacedBounds, validate_flat, validate_placed,
};
use spinext_core::{Error, FillRule, FlatPath, Path, Placed, Transform, flatten, place};
use spinext_testkit::flat::{by_hand_inputs, clamp_inputs, generated_inputs};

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
/// axis (as `flat_validate.rs`).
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

/// The rectangle (0, 0), (10, 0), (10, 7), (0, 7), one subpath.
fn base() -> FlatPath {
    flat_of(vec![[0, 0], [10, 0], [10, 7], [0, 7]], vec![4])
}

/// The invalid cases of `flat_validate.rs`'s `each_invalid_flat_path_case`.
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
    let n = (1usize << 20) + 1;
    let points: Vec<[i32; 2]> = (0..n)
        .map(|i| [(i % 1000) as i32, (i / 1000) as i32])
        .collect();
    out.push(("n = 2^20 + 1", flat_of(points, vec![n as u32])));
    out
}

/// The extremes `validate_flat` admits (`flat_validate.rs`'s
/// `the_extremes_pass`).
fn extreme_flats() -> Vec<(&'static str, FlatPath)> {
    let mut out = Vec::new();
    let mut f = base();
    f.exp = -988;
    f.half_extent = 2f64.powi(-960);
    out.push(("e = -988", f));
    let mut f = base();
    f.exp = 931;
    f.half_extent = 2f64.powi(960) * (1.0 - f64::EPSILON / 2.0);
    out.push(("e = 931", f));
    let q = 1 << 29;
    out.push((
        "|q| = 2^29 = Q",
        flat_of(vec![[q, -q], [-q, q], [q, q], [-q, -q]], vec![4]),
    ));
    out.push((
        "equal ends and single-vertex subpaths",
        flat_of(
            vec![[5, 5], [0, 0], [4, 0], [0, 3], [9, 9]],
            vec![1, 1, 4, 4, 5],
        ),
    ));
    out
}

/// A flattened input: its name, the path and each placement's (M, t).
type Flattened = (String, FlatPath, Vec<(Transform, [f64; 2])>);

/// Every path of design/016's by-hand, clamp and generated inputs that
/// `flatten` accepts, with each placement's (M, t).
fn flattened() -> Vec<Flattened> {
    let mut inputs = by_hand_inputs();
    inputs.extend(clamp_inputs());
    inputs.extend(generated_inputs(0x018_0c4e, 200));
    let mut out = Vec::new();
    for input in inputs {
        let Ok(flat) = flatten(&input.path, input.rule, input.level) else {
            continue;
        };
        let placements = input
            .placements
            .iter()
            .map(|&(m, t)| (Transform::new(m[0], m[1], m[2], m[3]), t))
            .collect();
        out.push((input.name, flat, placements));
    }
    let mut p = Path::new();
    p.move_to(3.0, 4.0);
    for (name, path) in [("empty", Path::new()), ("one MoveTo", p)] {
        let flat = flatten(&path, FillRule::NonZero, 1.0).expect("flattens");
        out.push((
            name.to_owned(),
            flat,
            vec![(Transform::IDENTITY, [0.25, 0.5])],
        ));
    }
    out
}

/// `CheckedFlat::new`'s outcome as `validate_flat`'s: the path and its
/// figures, or the error.
fn checked_flat(f: &FlatPath) -> Result<(FlatPath, FlatFigures), Error> {
    CheckedFlat::new(f.clone()).map(|c| (c.path().clone(), *c.figures()))
}

/// `CheckedFlat::new` equals `validate_flat`, value for value and error
/// for error: every flattened path of the inputs, the extremes, and each
/// invalid case.
///
/// Mutations caught: `new` skipping `validate_flat` (an invalid case
/// gives `Ok`); `new` keeping figures other than `validate_flat`'s (a
/// figure computed again, or one field defaulted); `new` storing a path
/// other than the one given (its points sorted or deduplicated); `new`
/// returning another error than `validate_flat`'s.
#[test]
#[ignore = "h2"]
fn checked_flat_equals_validate_flat() {
    let mut valid = 0;
    for (name, f, _) in flattened() {
        let want = validate_flat(&f).map(|fig| (f.clone(), fig));
        assert!(want.is_ok(), "{name}: flatten's output is valid");
        assert_eq!(checked_flat(&f), want, "{name}");
        valid += 1;
    }
    for (name, f) in extreme_flats() {
        let want = validate_flat(&f).map(|fig| (f.clone(), fig));
        assert!(want.is_ok(), "{name}");
        assert_eq!(checked_flat(&f), want, "{name}");
        valid += 1;
    }
    assert!(valid > 200, "{valid} valid paths");
    for (name, f) in invalid_flats() {
        assert_eq!(
            validate_flat(&f).err(),
            Some(Error::InvalidFlatPath),
            "{name}"
        );
        assert_eq!(
            CheckedFlat::new(f).err(),
            Some(Error::InvalidFlatPath),
            "{name}"
        );
    }
}

/// The witness of the rectangle (0, 0), (10, 0), (10, 7), (0, 7): its
/// path unchanged; figures n = 4, one subpath, stored box [0, 10, 0, 7],
/// L_x = 10 + 0 + 10 + 0 = 20, L_y = 0 + 7 + 0 + 7 = 14, Q = [10, 7],
/// not empty, the path's other fields carried.
///
/// Mutations caught: the closing segment left out of L (L_x 10, L_y 7);
/// a field of the path not carried into the figures.
#[test]
#[ignore = "h2"]
fn checked_flat_figures_by_hand() {
    let f = base();
    let c = CheckedFlat::new(f.clone()).expect("valid");
    assert_eq!(c.path(), &f);
    let want = FlatFigures {
        rule: FillRule::NonZero,
        level: 1.0,
        bbox: [-1.0, 1.0, -1.0, 1.0],
        origin: [0.0, 0.0],
        half_extent: 1.0,
        exp: 0,
        q_max: [10, 7],
        empty: false,
        segments: 4,
        subpaths: 1,
        stored_box: [0, 10, 0, 7],
        lx: 20,
        ly: 14,
    };
    assert_eq!(c.figures(), &want);
}

/// `CheckedPlaced::new`'s outcome as `validate_placed`'s: the placement
/// and its bounds, or the error.
fn checked_placed(f: &FlatFigures, p: Placed) -> Result<(Placed, PlacedBounds), Error> {
    CheckedPlaced::new(f, p).map(|c| (c.placed(), c.bounds()))
}

/// The range and G6 cases of `flat_validate.rs` (`corner_box_range`,
/// the diamond, `g6_row_check_exactly`): (name, path, placement), half
/// of them out of range.
fn range_cases() -> Vec<(String, FlatPath, Placed)> {
    let mut out = Vec::new();
    let tri = |a: [i32; 2]| flat_of(vec![[0, 0], a, [a[0] / 2, a[1] / 2 + 1]], vec![3]);
    for (name, f) in [
        ("X = 2^20", tri([LIMIT, 0])),
        ("X = 2^20 + 1", tri([LIMIT + 1, 0])),
        ("X = -2^20", tri([-LIMIT, 0])),
        ("X = -2^20 - 1", tri([-LIMIT - 1, 0])),
        (
            "Y = 2^20",
            flat_of(vec![[0, 0], [1, LIMIT], [0, 1]], vec![3]),
        ),
        (
            "Y = 2^20 + 1",
            flat_of(vec![[0, 0], [1, LIMIT + 1], [0, 1]], vec![3]),
        ),
    ] {
        out.push((name.to_owned(), f, UNIT));
    }
    let h = LIMIT / 2;
    out.push((
        "the diamond's box corner".to_owned(),
        flat_of(
            vec![[2 * h, 0], [0, 2 * h], [-2 * h, 0], [0, -2 * h]],
            vec![4],
        ),
        Placed {
            a: [1 << K, 1 << K, 0, 1 << K],
            c: [0, 0],
        },
    ));
    let a_pass = (1i64 << 34) - (1 << 9) - 1;
    let a_fail = (1i64 << 34) - (1 << 9);
    let c_pass = (1i64 << 29) - 1;
    for axis in 0..2 {
        let mut f = flat_of(vec![[0, 0], [1, 0], [1, 1], [0, 1]], vec![4]);
        f.q_max = [1, 1];
        f.q_max[axis] = 1 << 29;
        for row in 0..2 {
            for (name, entry, c) in [
                ("2^63 - 1 through A", a_pass, c_pass),
                ("2^63 through A", a_fail, 0),
                ("2^63 through C", a_pass, c_pass + 1),
            ] {
                let mut a = [0i64; 4];
                a[2 * (1 - row) + (1 - axis)] = 1 << K;
                a[2 * row + axis] = entry;
                let mut cc = [0i64; 2];
                cc[row] = c;
                out.push((
                    format!("G6, Q on axis {axis}, row {row}: {name}"),
                    f.clone(),
                    Placed { a, c: cc },
                ));
            }
        }
    }
    out
}

/// `CheckedPlaced::new` equals `validate_placed`, value for value and
/// error for error: `place`'s output on every flattened input (and that
/// placement with C_x moved by 2^21 subpixels, past the range), and the range
/// and G6 cases.
///
/// Mutations caught: `new` skipping `validate_placed` (a refused case
/// gives `Ok`); `new` keeping bounds other than `validate_placed`'s (P or
/// I computed again without a term); `new` storing another placement (C
/// rounded); `new` returning another error.
#[test]
#[ignore = "h2"]
fn checked_placed_equals_validate_placed() {
    let (mut ok, mut err) = (0, 0);
    let mut check = |name: &str, fig: &FlatFigures, p: Placed| {
        let want = validate_placed(fig, &p).map(|b| (p, b));
        if want.is_ok() {
            ok += 1;
        } else {
            err += 1;
        }
        assert_eq!(checked_placed(fig, p), want, "{name}");
    };
    for (name, f, placements) in flattened() {
        let fig = validate_flat(&f).expect("valid");
        for (k, (m, t)) in placements.into_iter().enumerate() {
            let Ok(p) = place(&f, m, t) else {
                continue;
            };
            check(&format!("{name} placement {k}"), &fig, p);
            let mut far = p;
            far.c[0] = far.c[0].saturating_add(1i64 << (K + 21));
            check(
                &format!("{name} placement {k}, X moved by 2^21 subpixels"),
                &fig,
                far,
            );
        }
    }
    for (name, f, p) in range_cases() {
        let fig = validate_flat(&f).expect("valid");
        check(&name, &fig, p);
    }
    assert!(ok > 300 && err > 100, "{ok} accepted, {err} refused");
}

/// The rectangle's bounds by hand. Under A = 2^39·I, C = 0 its vertices
/// are its points: corner box X 0 to 10, Y 0 to 7, so row0 = column0 = 0
/// and rows = columns = 1; the numerator (|A00| + |A10|)·L_x + (|A01| +
/// |A11|)·L_y = 2^39·(20 + 14) = 34·2^39, so P = ⌈34/32⌉ + ⌈4/16⌉ + 12 =
/// 2 + 1 + 12 = 15 and I = ⌈34/256⌉ + ⌈4/128⌉ + ⌈36/8⌉ = 1 + 1 + 5 = 7.
/// With C = 2^39·(100, 64), X 100 to 110 and Y 64 to 71: column0 3, row0
/// 2, one row and one column; P and I unchanged. With A = 2^40·I: X 0 to
/// 20, Y 0 to 14, numerator 68·2^39: P = 3 + 1 + 12 = 16, I = 1 + 1 + 5
/// = 7.
///
/// Mutations caught: the witness's bounds not `validate_placed`'s (P
/// without its 3n term, the corner box in subpixels).
#[test]
#[ignore = "h2"]
fn checked_placed_bounds_by_hand() {
    let fig = validate_flat(&base()).expect("valid");
    let shifted = Placed {
        a: UNIT.a,
        c: [100 << K, 64 << K],
    };
    let doubled = Placed {
        a: [1 << (K + 1), 0, 0, 1 << (K + 1)],
        c: [0, 0],
    };
    for (name, p, want) in [
        (
            "unit",
            UNIT,
            PlacedBounds {
                row0: 0,
                column0: 0,
                rows: 1,
                columns: 1,
                pieces: 15,
                items: 7,
            },
        ),
        (
            "shifted",
            shifted,
            PlacedBounds {
                row0: 2,
                column0: 3,
                rows: 1,
                columns: 1,
                pieces: 15,
                items: 7,
            },
        ),
        (
            "doubled",
            doubled,
            PlacedBounds {
                row0: 0,
                column0: 0,
                rows: 1,
                columns: 1,
                pieces: 16,
                items: 7,
            },
        ),
    ] {
        let c = CheckedPlaced::new(&fig, p).expect(name);
        assert_eq!(c.placed(), p, "{name}");
        assert_eq!(c.bounds(), want, "{name}");
    }
}

/// The rectangle's figures and its witness under A = 2^39·I, C = 0.
fn witness() -> (FlatFigures, CheckedPlaced) {
    let fig = validate_flat(&base()).expect("valid");
    let c = CheckedPlaced::new(&fig, UNIT).expect("in range");
    (fig, c)
}

/// `fits` is true on the figures the witness was made from, and on the
/// figures of the same points under another level, rule, box, origin, h
/// or e (none of which `validate_placed` reads).
///
/// Mutations caught: `fits` comparing every field of the figures (a
/// field it need not read changes the answer); `fits` always false.
#[test]
#[ignore = "h2"]
fn fits_its_own_figures() {
    let (fig, c) = witness();
    assert!(c.fits(&fig), "its own figures");
    type Change = (&'static str, fn(&mut FlatFigures));
    let changes: [Change; 8] = [
        ("rule", |f| f.rule = FillRule::EvenOdd),
        ("level", |f| f.level = 2.0),
        ("bbox", |f| f.bbox = [-3.0, 5.0, -2.0, 9.0]),
        ("origin", |f| f.origin = [1.5, -2.5]),
        ("half_extent", |f| f.half_extent = 7.0),
        ("exp", |f| f.exp = 3),
        ("empty", |f| f.empty = true),
        ("subpaths", |f| f.subpaths = 2),
    ];
    for (name, change) in changes {
        let mut g = fig;
        change(&mut g);
        assert_ne!(g, fig, "{name} changed");
        assert!(
            c.fits(&g),
            "{name} changed: validate_placed does not read it"
        );
    }
}

/// `fits` is false when any one field `validate_placed` reads is changed
/// alone, by one up and by one down: `segments`, each of `q_max`, each of
/// `stored_box`, `lx`, `ly`.
///
/// Mutations caught: `fits` ignoring any one of the key's eleven words
/// (`lx` among them); `fits` comparing a field with ≤ for = (the change
/// down passes).
#[test]
#[ignore = "h2"]
fn fits_no_figures_with_one_field_changed() {
    let (fig, c) = witness();
    type Change = (&'static str, fn(&mut FlatFigures, i64));
    let changes: [Change; 10] = [
        ("segments", |f, d| {
            f.segments = (i64::from(f.segments) + d) as u32
        }),
        ("q_max[0]", |f, d| {
            f.q_max[0] = (i64::from(f.q_max[0]) + d) as u32
        }),
        ("q_max[1]", |f, d| {
            f.q_max[1] = (i64::from(f.q_max[1]) + d) as u32
        }),
        ("stored_box[0]", |f, d| f.stored_box[0] += d as i32),
        ("stored_box[1]", |f, d| f.stored_box[1] += d as i32),
        ("stored_box[2]", |f, d| f.stored_box[2] += d as i32),
        ("stored_box[3]", |f, d| f.stored_box[3] += d as i32),
        ("lx", |f, d| f.lx = (f.lx as i64 + d) as u64),
        ("ly", |f, d| f.ly = (f.ly as i64 + d) as u64),
        ("lx and ly swapped", |f, _| {
            std::mem::swap(&mut f.lx, &mut f.ly)
        }),
    ];
    for (name, change) in changes {
        for d in [1, -1] {
            let mut g = fig;
            change(&mut g, d);
            assert_ne!(g, fig, "{name} {d:+}");
            assert!(!c.fits(&g), "{name} changed by {d:+}");
        }
    }
}

/// A witness fits the figures of another path only when the key's
/// fields agree: the rectangle's witness does not fit a square's, nor
/// the rectangle's at another Q; a square's witness made from figures
/// carrying the rectangle's key fields fits the rectangle's.
///
/// Mutations caught: `fits` comparing the placement or the bounds
/// instead of the figures; `fits` true for every figures of the same n.
#[test]
#[ignore = "h2"]
fn fits_other_paths_by_their_key() {
    let (fig, c) = witness();
    let square =
        validate_flat(&flat_of(vec![[0, 0], [10, 0], [10, 10], [0, 10]], vec![4])).expect("valid");
    assert_eq!(square.segments, fig.segments, "the same n");
    assert!(!c.fits(&square), "a square of the same n");
    let mut wide = base();
    wide.q_max = [1 << 20, 7];
    let wide = validate_flat(&wide).expect("valid");
    assert!(!c.fits(&wide), "the rectangle at a larger Q");
    let mut other = square;
    other.stored_box = fig.stored_box;
    other.lx = fig.lx;
    other.ly = fig.ly;
    other.q_max = fig.q_max;
    other.rule = FillRule::EvenOdd;
    let d = CheckedPlaced::new(&other, UNIT).expect("in range");
    assert!(d.fits(&fig), "figures whose key fields are the rectangle's");
    assert_eq!(d.bounds(), c.bounds(), "the same key gives the same bounds");
}
