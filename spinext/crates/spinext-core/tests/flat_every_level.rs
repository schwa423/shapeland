// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/032 step a0: `CheckedFlat::flatten`, which flattens and checks a
//! path and marks the witness of a path without a curve command, and
//! `CheckedFlat::every_level`, which reads the mark.
//!
//! - `flatten_is_new_of_flatten`, `flatten_is_new_of_flatten_on_corpus`:
//!   path, figures and errors are those of `CheckedFlat::new(flatten(..))`,
//!   and the mark is the definition's, on design/016's inputs and on the
//!   corpus.
//! - `errors_by_hand`: each error `flatten` has, and which of two comes
//!   first.
//! - `the_mark_by_hand`: which paths are marked, at any level and rule.
//! - `new_never_marks`: a flat of unknown origin counts as curved.
//! - `equality_reads_the_mark`: two witnesses that differ in the mark
//!   alone are not equal.
//! - `a_marked_flat_is_the_flat_of_every_level`: what the mark claims.
//!
//! Each test's comment names the mutations it is meant to catch.

use spinext_core::flat::CheckedFlat;
use spinext_core::{
    Error, FillRule, FlatPath, Path, PathCommand, PathGrammarError, Point, flatten,
};
use spinext_testkit::flat::{
    FlatInput, by_hand_inputs, clamp_inputs, corpus_inputs, generated_inputs,
};

const RULES: [FillRule; 2] = [FillRule::NonZero, FillRule::EvenOdd];

/// The definition, written on its own: no command is a curve.
fn curve_free(path: &Path) -> bool {
    path.commands.iter().all(|c| match c {
        PathCommand::MoveTo(_) | PathCommand::LineTo(_) | PathCommand::Close => true,
        PathCommand::QuadTo(..) | PathCommand::CubicTo(..) => false,
    })
}

/// How many inputs were marked, not marked and refused.
#[derive(Debug, Default)]
struct Seen {
    marked: usize,
    curved: usize,
    refused: usize,
}

/// `CheckedFlat::flatten` of one input against `flatten`, then
/// `CheckedFlat::new`; the mark against [`curve_free`].
fn check(what: &str, path: &Path, rule: FillRule, level: f64, seen: &mut Seen) {
    let want = flatten(path, rule, level).and_then(CheckedFlat::new);
    match (CheckedFlat::flatten(path, rule, level), want) {
        (Ok(got), Ok(want)) => {
            assert_eq!(got.path(), want.path(), "{what}: the path");
            assert_eq!(got.figures(), want.figures(), "{what}: the figures");
            assert_eq!(got.every_level(), curve_free(path), "{what}: the mark");
            assert!(!want.every_level(), "{what}: marked by `new`");
            match got.every_level() {
                true => seen.marked += 1,
                false => seen.curved += 1,
            }
        }
        (Err(got), Err(want)) => {
            assert_eq!(got, want, "{what}: the error");
            seen.refused += 1;
        }
        (got, want) => panic!("{what}: ok {}, want ok {}", got.is_ok(), want.is_ok()),
    }
}

fn check_all(inputs: &[FlatInput]) -> Seen {
    let mut seen = Seen::default();
    for i in inputs {
        check(&i.name, &i.path, i.rule, i.level, &mut seen);
        // The same path with its curves made lines to their end points:
        // the inputs have few paths without a curve.
        let lines = Path {
            commands: i
                .path
                .commands
                .iter()
                .map(|&c| match c {
                    PathCommand::QuadTo(_, p) | PathCommand::CubicTo(_, _, p) => {
                        PathCommand::LineTo(p)
                    }
                    c => c,
                })
                .collect(),
        };
        let name = format!("{}, as lines", i.name);
        check(&name, &lines, i.rule, i.level, &mut seen);
    }
    seen
}

/// Every by-hand, clamp and generated input of design/016, and each with
/// its curves made lines.
///
/// Mutations caught: the constructor flattening at another level or rule;
/// `validate_flat` left out or run on another path; a mark set for every
/// path, for none, or by the last command alone.
#[test]
fn flatten_is_new_of_flatten() {
    let mut inputs = by_hand_inputs();
    inputs.extend(clamp_inputs());
    inputs.extend(generated_inputs(0x032_0a0a, 400));
    let seen = check_all(&inputs);
    assert!(seen.marked > 200 && seen.curved > 200, "{seen:?}");
    assert!(seen.refused < seen.marked, "{seen:?}");
}

/// The corpus's paths (required with `SPINEXT_REQUIRE_CORPUS=1`).
///
/// Mutations caught: as above, on paths nobody wrote for this.
#[test]
fn flatten_is_new_of_flatten_on_corpus() {
    let step = if cfg!(debug_assertions) { 16 } else { 1 };
    let Some(inputs) = corpus_inputs(step, 0x0032_c0c0) else {
        assert!(
            !spinext_testkit::conformance::corpus_required(),
            "the corpus is required and absent"
        );
        eprintln!("corpus absent, skipped");
        return;
    };
    let seen = check_all(&inputs);
    assert!(seen.marked > 0 && seen.curved > 0, "{seen:?}");
}

/// Each error of `flatten`, for a path with and without a curve, and the
/// order of two: the grammar, then the level, then the coordinates, then
/// the counts, then the extent.
///
/// Mutations caught: an error replaced by a witness, or by
/// `InvalidFlatPath` from the check that follows; the level or the
/// coordinates checked by the constructor itself, in another order.
#[test]
fn errors_by_hand() {
    use PathCommand::{Close, CubicTo, LineTo, MoveTo, QuadTo};
    let p = Point::new;
    let (o, nan) = (p(0.0, 0.0), p(f64::NAN, 1.0));
    let huge = 2f64.powi(1000);
    let grammar = |command, error| Error::PathGrammar { command, error };
    let many: Vec<PathCommand> = (0..=1 << 20)
        .map(|i| {
            let q = p(f64::from(i % 1021), f64::from(i % 509));
            if i == 0 { MoveTo(q) } else { LineTo(q) }
        })
        .collect();
    let cases: Vec<(&str, Vec<PathCommand>, f64, Error)> = vec![
        (
            "a line first, at level NaN",
            vec![LineTo(nan)],
            f64::NAN,
            grammar(0, PathGrammarError::DrawingWithoutMoveTo),
        ),
        (
            "a line after a close",
            vec![MoveTo(o), Close, LineTo(o)],
            1.0,
            grammar(2, PathGrammarError::CommandAfterClose),
        ),
        ("level 0, empty", vec![], 0.0, Error::InvalidLevel),
        (
            "level infinity, before a NaN",
            vec![MoveTo(nan)],
            f64::INFINITY,
            Error::InvalidLevel,
        ),
        (
            "a NaN in a line",
            vec![MoveTo(o), LineTo(nan)],
            1.0,
            Error::NonFinitePoint { command: 1 },
        ),
        (
            "a NaN in a control point",
            vec![MoveTo(o), LineTo(o), QuadTo(nan, o)],
            1.0,
            Error::NonFinitePoint { command: 2 },
        ),
        (
            "2^20 + 1 lines",
            many,
            1.0,
            Error::TooManySegments {
                count: (1 << 20) + 1,
            },
        ),
        (
            "a curve at f64::MAX",
            vec![MoveTo(o), CubicTo(p(9.0, 1.0), p(0.0, 7.0), p(3.0, 3.0))],
            f64::MAX,
            Error::TooManySegments {
                count: (1 << 20) + 1,
            },
        ),
        (
            "too large",
            vec![MoveTo(p(-huge, 0.0)), LineTo(p(huge, 1.0)), LineTo(o)],
            1.0,
            Error::ExtentOutOfRange,
        ),
    ];
    for (what, commands, level, want) in cases {
        let path = Path { commands };
        for rule in RULES {
            assert_eq!(
                CheckedFlat::flatten(&path, rule, level).err(),
                Some(want),
                "{what}"
            );
            check(what, &path, rule, level, &mut Seen::default());
        }
    }
}

/// Paths and whether each is marked: exactly when it has no `QuadTo` and
/// no `CubicTo`, whatever else it lacks and wherever the curve is.
fn by_hand() -> Vec<(&'static str, Vec<PathCommand>, bool)> {
    use PathCommand::{Close, CubicTo, LineTo, MoveTo, QuadTo};
    let p = Point::new;
    let (o, a, b, c) = (p(0.0, 0.0), p(4.0, 0.0), p(8.0, 0.0), p(3.0, 9.0));
    vec![
        ("no command", vec![], true),
        ("one move", vec![MoveTo(a)], true),
        ("moves only", vec![MoveTo(o), MoveTo(a), MoveTo(c)], true),
        ("closed without a line", vec![MoveTo(a), Close], true),
        ("a line", vec![MoveTo(o), LineTo(c)], true),
        (
            "a triangle",
            vec![MoveTo(o), LineTo(a), LineTo(c), Close],
            true,
        ),
        ("a line to its start", vec![MoveTo(o), LineTo(o)], true),
        ("a quadratic", vec![MoveTo(o), QuadTo(c, b)], false),
        ("a cubic", vec![MoveTo(o), CubicTo(c, a, b)], false),
        (
            "lines, then a quadratic",
            vec![MoveTo(o), LineTo(a), LineTo(c), QuadTo(b, o), Close],
            false,
        ),
        (
            "a cubic, then lines",
            vec![MoveTo(o), CubicTo(c, a, b), LineTo(c), LineTo(a), Close],
            false,
        ),
        (
            "a curve between lines",
            vec![MoveTo(o), LineTo(a), QuadTo(c, b), LineTo(c), Close],
            false,
        ),
        (
            "a curve in the first of two subpaths",
            vec![MoveTo(o), QuadTo(c, b), Close, MoveTo(a), LineTo(c)],
            false,
        ),
        (
            "a curve in the second subpath",
            vec![MoveTo(o), LineTo(a), Close, MoveTo(b), CubicTo(a, c, o)],
            false,
        ),
        // The flat of this one has one segment at every level, as a line's.
        (
            "a quadratic on one line",
            vec![MoveTo(o), QuadTo(a, b)],
            false,
        ),
        (
            "a cubic on one line",
            vec![MoveTo(o), CubicTo(o, b, b)],
            false,
        ),
        (
            "a cubic of one point",
            vec![MoveTo(a), CubicTo(a, a, a)],
            false,
        ),
    ]
}

/// [`by_hand`] at three levels and both rules.
///
/// Mutations caught: only `CubicTo`, or only `QuadTo`, looked for; only
/// the first or the last drawing command, or subpath, looked at; "has a
/// `LineTo`" in place of "has no curve"; the empty path's early return
/// without the mark; a flat with no segment not marked; "every curve gave
/// one segment" taken for "no curve".
#[test]
fn the_mark_by_hand() {
    for (what, commands, want) in by_hand() {
        let path = Path { commands };
        for rule in RULES {
            for level in [2f64.powi(-20), 1.0, 64.0] {
                let got = CheckedFlat::flatten(&path, rule, level)
                    .unwrap_or_else(|e| panic!("{what} at {level}: {e}"));
                assert_eq!(got.every_level(), want, "{what} at {level}");
                assert_eq!(got.clone().every_level(), want, "{what}: a clone");
                assert_eq!(got.figures().rule, rule, "{what}");
                assert_eq!(got.figures().level.to_bits(), level.to_bits(), "{what}");
            }
        }
    }
}

/// `CheckedFlat::new` of a flat, whether `flatten` made it, a marked
/// witness held it or it was built by hand, is not marked.
///
/// Mutations caught: `new` marking a flat it cannot know, or all flats
/// with no point.
#[test]
fn new_never_marks() {
    for (what, commands, _) in by_hand() {
        let path = Path { commands };
        let flat = flatten(&path, FillRule::NonZero, 4.0).expect("flattens");
        let marked = CheckedFlat::flatten(&path, FillRule::NonZero, 4.0).expect("flattens");
        for flat in [flat, marked.path().clone()] {
            let c = CheckedFlat::new(flat).expect("valid");
            assert!(!c.every_level(), "{what}");
        }
    }
    let by_literal = FlatPath {
        rule: FillRule::NonZero,
        level: 1.0,
        bbox: [-1.0, 1.0, -1.0, 1.0],
        origin: [0.0, 0.0],
        half_extent: 1.0,
        exp: 0,
        q_max: [10, 7],
        points: vec![[0, 0], [10, 0], [10, 7], [0, 7]],
        subpath_ends: vec![4],
    };
    assert!(!CheckedFlat::new(by_literal).expect("valid").every_level());
}

/// The witness of [`by_hand`]'s paths from `CheckedFlat::flatten` equals
/// the one from `new` exactly when it is not marked, and equals its own
/// like.
///
/// Mutations caught: an equality written by hand that leaves the mark
/// out.
#[test]
fn equality_reads_the_mark() {
    for (what, commands, marked) in by_hand() {
        let path = Path { commands };
        let make = || CheckedFlat::flatten(&path, FillRule::EvenOdd, 2.0).expect("flattens");
        let bare = CheckedFlat::new(make().path().clone()).expect("valid");
        assert_eq!(make(), make(), "{what}");
        assert_eq!(make() == bare, !marked, "{what}");
    }
}

/// A marked flat of every by-hand path is, but for the level it carries,
/// the flat at each of 2,098 powers of two and at `f64::MAX`. The rest of
/// the claim (extremes, seeded paths) is in `spinext-retain`'s
/// `flat_layer_shared.rs`.
///
/// Mutations caught: a rule that reads the level for a line.
#[test]
fn a_marked_flat_is_the_flat_of_every_level() {
    // The powers of two an `f64` holds, the subnormal ones first.
    let levels = (0..52)
        .map(|j| f64::from_bits(1 << j))
        .chain((1..=2046).map(|e| f64::from_bits(e << 52)))
        .chain([f64::MAX]);
    let paths: Vec<(&str, Path)> = by_hand()
        .into_iter()
        .filter(|c| c.2)
        .map(|(what, commands, _)| (what, Path { commands }))
        .collect();
    let mut count = 0;
    for level in levels {
        count += 1;
        for (what, path) in &paths {
            let at = |l| CheckedFlat::flatten(path, FillRule::NonZero, l).expect("flattens");
            let (one, mut there) = (at(1.0), at(level).path().clone());
            assert_eq!(there.level.to_bits(), level.to_bits(), "{what}");
            there.level = 1.0;
            assert_eq!(&there, one.path(), "{what}: {level:e}");
        }
    }
    assert_eq!(count, 2_099);
}
