// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second preparation (R19b, design/016) against the independent
//! reference of `spinext-testkit` (`flat_reference`) and its fixture
//! `fixtures/flatten.json`, through the checks of `spinext_testkit::flat`.
//!
//! The tests live here because `spinext-core` already has the testkit as
//! a dev-dependency (design/016's layering: the testkit depends on
//! `spinext-core`, never the reverse, so the checks take the functions as
//! parameters). Each is ignored by the step that makes it pass: p3-1
//! writes `flatten` and its `Error` variants, p3-2 `place`,
//! `transform_point` and `transform_flat`.

use spinext_core::{Error, FillRule, Path, Point, Transform};
use spinext_testkit::flat::{
    ErrorClass, Failures, FlatFns, check_clamp_fixtures, check_flatten_fixtures, check_inputs,
    check_place_fixtures, corpus_inputs, generated_inputs, square_9_10,
};

/// Maps `spinext-core`'s errors onto the classes the checks compare.
///
/// STAND-IN for p3-1: the existing variants R19b reuses are classified;
/// the variants p3-1 adds (F1's non-finite point with its command, the
/// invalid level, F5's extent, and `Refused(Refusal)` with
/// `Refusal::{Level, Range, Origin, Matrix, Rows, Budget}` mapped to
/// `ErrorClass::Refused`) must be added here as arms.
/// F2's curve with r above 2^20 is R21's error of too many segments (R19b
/// F2), so it classifies as `ErrorClass::TooManySegments` with no arm of
/// its own.
fn classify(e: &Error) -> ErrorClass {
    match *e {
        Error::PathGrammar { command, error } => ErrorClass::Grammar { command, error },
        Error::NonFiniteTransform => ErrorClass::NonFiniteTransform,
        Error::TooManySegments { .. } => ErrorClass::TooManySegments,
        Error::NonFinitePoint { command } => ErrorClass::NonFinitePoint { command },
        Error::InvalidLevel => ErrorClass::Level,
        Error::ExtentOutOfRange => ErrorClass::Extent,
        Error::Refused(r) => {
            use spinext_core::Refusal as R;
            use spinext_testkit::flat_reference::Refusal as Ref;
            ErrorClass::Refused(match r {
                R::Level => Ref::Level,
                R::Range => Ref::Range,
                R::Origin => Ref::Origin,
                R::Matrix => Ref::Matrix,
                R::Rows => Ref::Rows,
                R::Budget => Ref::Budget,
            })
        }
        _ => ErrorClass::Other,
    }
}

const FNS: FlatFns = FlatFns {
    flatten: spinext_core::flatten,
    place: spinext_core::place,
    transform_point: spinext_core::transform_point,
    transform_flat: spinext_core::transform_flat,
    classify,
};

#[track_caller]
fn assert_none(what: &str, failures: Failures) {
    assert!(
        failures.is_empty(),
        "{what}: {} failures, first {:#?}",
        failures.len(),
        &failures[..failures.len().min(10)]
    );
}

/// Every fixture case's flattened path or error, bit for bit.
#[test]
fn flatten_matches_fixtures() {
    assert_none("flatten fixtures", check_flatten_fixtures(&FNS));
}

/// Seeded paths and levels beyond the fixture, against the reference.
#[test]
fn flatten_matches_reference_seeded() {
    for seed in 1..=8u64 {
        let inputs = generated_inputs(0x0165_5eed + seed, 200);
        assert_none(&format!("seed {seed}"), check_inputs(&FNS, &inputs, false));
    }
}

/// A path of exactly 2^20 stored segments flattens; one more is an error.
#[test]
fn flatten_count_at_2_20() {
    let k2 = spinext_testkit::flat_reference::K2;
    let mut s = (((1u64 << 20) - 1) as f64).powi(2) / k2;
    while ((1.0 * s) * k2).sqrt().ceil() > ((1u64 << 20) - 1) as f64 {
        s = spinext_testkit::flat::down(s);
    }
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .quad_to(Point::new(0.0, 0.0), Point::new(1.0, 0.0));
    let f = spinext_core::flatten(&p, FillRule::NonZero, s).expect("2^20 segments");
    assert_eq!(f.points.len(), 1 << 20);
    p.move_to(2.0, 2.0).line_to(3.0, 3.0);
    let e = spinext_core::flatten(&p, FillRule::NonZero, s).expect_err("2^20 + 2 segments");
    assert_eq!(classify(&e), ErrorClass::TooManySegments);
}

/// F6's clamp (the fixture's `clamp` cases): a curve point evaluated
/// outside the box stores the box edge's q; each placement's integers,
/// vertices and prepared fill.
#[test]
#[ignore = "p3-2"]
fn flatten_clamps_to_the_box() {
    assert_none("clamp fixtures", check_clamp_fixtures(&FNS, true));
}

/// Example 9.10, through the implementation, the segments in order.
#[test]
#[ignore = "p3-2"]
fn example_9_10() {
    let flat = spinext_core::flatten(&square_9_10(), FillRule::NonZero, 2.0).expect("flattens");
    assert_eq!(flat.exp, -28);
    let p = spinext_core::place(&flat, Transform::IDENTITY, [1.0 / 64.0, 0.0]).expect("placed");
    assert_eq!(p.a, [1 << 16, 0, 0, 1 << 16]);
    assert_eq!(p.c, [(1 << 44) + (1 << 38), 1 << 43]);
    assert_eq!(spinext_core::transform_point(&p, flat.points[0]), [1, 0]);
    let f = spinext_core::transform_flat(&flat, &p);
    let xs: Vec<[i32; 4]> = f
        .segments
        .iter()
        .map(|s| [s.x0, s.y0, s.x1, s.y1])
        .collect();
    assert_eq!(
        xs,
        vec![
            [1, 0, 65, 0],
            [65, 0, 65, 32],
            [65, 32, 1, 32],
            [1, 32, 1, 0]
        ]
    );
}

/// Every fixture case: flattened path, each placement's integers or its
/// error or refusal (G2 to G7 at their boundaries included), every
/// vertex, and the prepared fill.
#[test]
#[ignore = "p3-2"]
fn place_matches_fixtures() {
    assert_none("place fixtures", check_place_fixtures(&FNS));
}

/// Seeded placements beyond the fixture, against the reference.
#[test]
#[ignore = "p3-2"]
fn place_matches_reference_seeded() {
    for seed in 1..=8u64 {
        let inputs = generated_inputs(0x0169_1ac0 + seed, 200);
        assert_none(&format!("seed {seed}"), check_inputs(&FNS, &inputs, true));
    }
}

/// The corpus under similarities, shears and fractional translations at
/// two levels, against the reference (corpus required with
/// `SPINEXT_REQUIRE_CORPUS=1`).
#[test]
#[ignore = "p3-2"]
fn place_matches_reference_on_corpus() {
    let Some(inputs) = corpus_inputs(if cfg!(debug_assertions) { 16 } else { 1 }, 0x0016_c0c0)
    else {
        assert!(
            !spinext_testkit::conformance::corpus_required(),
            "the corpus is required and absent"
        );
        eprintln!("corpus absent, skipped");
        return;
    };
    assert_none("corpus", check_inputs(&FNS, &inputs, true));
}
