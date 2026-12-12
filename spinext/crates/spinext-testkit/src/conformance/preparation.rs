// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 1: preparation (R47 item 1).

use spinext_core::{
    Error, Fill, FillRule, Path, PathCommand, PathGrammarError, Point, PreparedFill, Segment,
    Transform,
};

use super::{Check, PrepareFn, Recorder, Report};
use crate::fixtures::{self, examples};

/// The rule a fixture or example mainly tests.
fn rule_of(fill: &Fill, expected: &Result<Vec<Segment>, Error>) -> &'static str {
    match expected {
        Err(Error::NonFiniteTransform | Error::ControlPointOutOfRange { .. }) => "R17",
        Err(Error::PathGrammar { .. }) => "R9",
        Err(Error::TooManySegments { .. }) => "R21",
        Err(_) => "R7",
        Ok(_) => {
            let curves = fill
                .path
                .commands
                .iter()
                .any(|c| matches!(c, PathCommand::QuadTo(..) | PathCommand::CubicTo(..)));
            if curves { "R19" } else { "R20" }
        }
    }
}

fn sorted(mut segs: Vec<Segment>) -> Vec<(i32, i32, i32, i32)> {
    let mut out: Vec<_> = segs.drain(..).map(|s| (s.x0, s.y0, s.x1, s.y1)).collect();
    out.sort_unstable();
    out
}

/// Compares a preparation result with the expected one. Segments are
/// compared as a multiset (R21: order carries no meaning), coordinates
/// exactly.
fn compare(
    rec: &mut Recorder,
    rule: &'static str,
    case: &str,
    fill: &Fill,
    expected: &Result<Vec<Segment>, Error>,
    actual: Result<PreparedFill, Error>,
) {
    match (expected, actual) {
        (Ok(want), Ok(got)) => {
            if got.rule != fill.rule {
                rec.fail(
                    "R21",
                    case,
                    format!("rule {:?}", fill.rule),
                    format!("rule {:?}", got.rule),
                );
            }
            let (want, got) = (sorted(want.clone()), sorted(got.segments));
            if want != got {
                let missing: Vec<_> = want.iter().filter(|s| !got.contains(s)).take(4).collect();
                let extra: Vec<_> = got.iter().filter(|s| !want.contains(s)).take(4).collect();
                rec.fail(
                    rule,
                    case,
                    format!("{} segments", want.len()),
                    format!(
                        "{} segments; missing e.g. {missing:?}; unexpected e.g. {extra:?}",
                        got.len()
                    ),
                );
            }
        }
        (Err(want), Err(got)) => {
            rec.expect_eq(rule, case, want, &got);
        }
        (Ok(want), Err(got)) => rec.fail(
            rule,
            case,
            format!("{} segments", want.len()),
            format!("error: {got:?}"),
        ),
        (Err(want), Ok(got)) => rec.fail(
            rule,
            case,
            format!("error {want:?}"),
            format!("{} segments", got.segments.len()),
        ),
    }
}

fn triangle() -> Path {
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(2.0, 0.0)
        .line_to(0.0, 2.0)
        .close();
    p
}

fn fill(path: Path, transform: Transform) -> Fill {
    Fill {
        path,
        rule: FillRule::NonZero,
        transform,
    }
}

/// Error cases written from R7, R9 and R17, with the error each must
/// raise.
fn error_cases() -> Vec<(String, Fill, Error)> {
    let mut out = Vec::new();
    for (i, bad) in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY]
        .into_iter()
        .enumerate()
    {
        for entry in 0..4 {
            let mut m = [1.0, 0.0, 0.0, 1.0];
            m[entry] = bad;
            out.push((
                format!("R17 transform entry {entry} non-finite ({i})"),
                fill(triangle(), Transform::new(m[0], m[1], m[2], m[3])),
                Error::NonFiniteTransform,
            ));
        }
    }
    let point_cases: [(&str, Vec<PathCommand>, usize); 6] = [
        (
            "R17 NaN MoveTo",
            vec![PathCommand::MoveTo(Point::new(f64::NAN, 0.0))],
            0,
        ),
        (
            "R17 infinite LineTo",
            vec![
                PathCommand::MoveTo(Point::new(0.0, 0.0)),
                PathCommand::LineTo(Point::new(0.0, f64::INFINITY)),
            ],
            1,
        ),
        (
            "R17 32·x overflows",
            vec![
                PathCommand::MoveTo(Point::new(0.0, 0.0)),
                PathCommand::LineTo(Point::new(1e308, 1.0)),
            ],
            1,
        ),
        (
            "R17 just past 2^15 px",
            vec![
                PathCommand::MoveTo(Point::new(0.0, 0.0)),
                PathCommand::LineTo(Point::new(1.0, 0.0)),
                PathCommand::LineTo(Point::new(0.0, -f64::from_bits(32768f64.to_bits() + 1))),
            ],
            2,
        ),
        (
            "R17 quadratic control point",
            vec![
                PathCommand::MoveTo(Point::new(0.0, 0.0)),
                PathCommand::QuadTo(Point::new(40000.0, 0.0), Point::new(0.0, 1.0)),
            ],
            1,
        ),
        (
            "R17 cubic control point",
            vec![
                PathCommand::MoveTo(Point::new(0.0, 0.0)),
                PathCommand::CubicTo(
                    Point::new(1.0, 1.0),
                    Point::new(2.0, f64::NAN),
                    Point::new(3.0, 0.0),
                ),
            ],
            1,
        ),
    ];
    for (name, commands, command) in point_cases {
        out.push((
            name.to_owned(),
            fill(Path { commands }, Transform::IDENTITY),
            Error::ControlPointOutOfRange { command },
        ));
    }
    let mut p = triangle();
    p.line_to(1.0, 1.0);
    out.push((
        "R9 LineTo after Close".to_owned(),
        fill(p, Transform::IDENTITY),
        Error::PathGrammar {
            command: 4,
            error: PathGrammarError::CommandAfterClose,
        },
    ));
    let mut p = triangle();
    p.close();
    out.push((
        "R9 Close after Close".to_owned(),
        fill(p, Transform::IDENTITY),
        Error::PathGrammar {
            command: 4,
            error: PathGrammarError::CommandAfterClose,
        },
    ));
    let mut p = Path::new();
    p.quad_to(Point::new(1.0, 1.0), Point::new(2.0, 0.0));
    out.push((
        "R9 drawing first".to_owned(),
        fill(p, Transform::IDENTITY),
        Error::PathGrammar {
            command: 0,
            error: PathGrammarError::DrawingWithoutMoveTo,
        },
    ));
    let mut p = Path::new();
    p.close().move_to(0.0, 0.0);
    out.push((
        "R9 Close first".to_owned(),
        fill(p, Transform::IDENTITY),
        Error::PathGrammar {
            command: 0,
            error: PathGrammarError::CloseWithoutMoveTo,
        },
    ));
    out
}

/// A single subpath with `n` vertices, all distinct from their neighbours
/// and the last distinct from the first, so it prepares to exactly `n`
/// segments: vertex k is ((k mod 1000) / 32, ⌊k / 1000⌋ / 32) px.
fn many_segments(n: usize) -> Fill {
    let mut commands = Vec::with_capacity(n);
    for k in 0..n {
        let p = Point::new((k % 1000) as f64 / 32.0, (k / 1000) as f64 / 32.0);
        commands.push(if k == 0 {
            PathCommand::MoveTo(p)
        } else {
            PathCommand::LineTo(p)
        });
    }
    fill(Path { commands }, Transform::IDENTITY)
}

/// Check 1: the prepare fixtures bit for bit; the examples of R18 to R20,
/// R22 and section 9; the errors of R7, R9 and R17 that preparation can
/// raise, and R21's segment limit on both sides.
///
/// R20's vertex limit (|X|, |Y| ≤ 2^20 after rounding) cannot be exceeded
/// by a fill that passes R17, since every flattened point is a convex
/// combination of control points within the limit, so it has no case.
pub fn check_preparation(prepare: PrepareFn) -> Report {
    let mut rec = Recorder::new(Check::Preparation);

    for case in fixtures::prepare_cases() {
        rec.case();
        let rule = rule_of(&case.fill, &case.expected);
        let name = format!("prepare fixture {}", case.name);
        compare(
            &mut rec,
            rule,
            &name,
            &case.fill,
            &case.expected,
            prepare(&case.fill),
        );
    }

    for ex in examples::prepare_examples() {
        rec.case();
        let expected = Ok(ex.segments.clone());
        let rule = if ex.name.starts_with("R22") {
            "R22"
        } else if ex.name == "R18" {
            "R18"
        } else {
            rule_of(&ex.fill, &expected)
        };
        compare(
            &mut rec,
            rule,
            &format!("example {}", ex.name),
            &ex.fill,
            &expected,
            prepare(&ex.fill),
        );
    }

    // R19's cubic: the specification states n = 9, so 10 segments, and
    // the end points.
    rec.case();
    let (cubic, count) = examples::r19_cubic();
    match prepare(&cubic) {
        Ok(got) => {
            let ends = got.segments.iter().any(|s| (s.x0, s.y0) == (0, 0))
                && got.segments.iter().any(|s| (s.x1, s.y1) == (192, 0))
                && got.segments.contains(&Segment::new(192, 0, 0, 0));
            if got.segments.len() != count || !ends {
                rec.fail(
                    "R19",
                    "example R19 cubic",
                    format!("{count} segments from (0, 0) to (192, 0) and back"),
                    format!("{:?}", got.segments),
                );
            }
        }
        Err(e) => rec.fail(
            "R19",
            "example R19 cubic",
            format!("{count} segments"),
            format!("error: {e:?}"),
        ),
    }

    for (name, fill, error) in error_cases() {
        rec.case();
        let expected = Err(error);
        compare(
            &mut rec,
            rule_of(&fill, &expected),
            &name,
            &fill,
            &expected,
            prepare(&fill),
        );
    }

    // R21: exactly 2^20 segments is allowed; one more is an error.
    let limit = spinext_core::limits::MAX_SEGMENTS_PER_FILL;
    rec.case();
    match prepare(&many_segments(limit)) {
        Ok(got) if got.segments.len() == limit => {}
        Ok(got) => rec.fail(
            "R21",
            "2^20 segments",
            format!("{limit} segments"),
            format!("{} segments", got.segments.len()),
        ),
        Err(e) => rec.fail(
            "R21",
            "2^20 segments",
            format!("{limit} segments"),
            format!("error: {e:?}"),
        ),
    }
    rec.case();
    let over = many_segments(limit + 1);
    compare(
        &mut rec,
        "R21",
        "2^20 + 1 segments",
        &over,
        &Err(Error::TooManySegments { count: limit + 1 }),
        prepare(&over),
    );

    rec.finish()
}
