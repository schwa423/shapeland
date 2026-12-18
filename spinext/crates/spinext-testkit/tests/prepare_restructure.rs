// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/011's testing plan for step rs1: `spinext_core::prepare` and a
//! reused `spinext_core::Preparer` compared bit for bit, output and
//! errors, with [`prepare_reference`], the frozen pre-rs1 algorithm.
//!
//! The inputs are the multi-app scenes at every granularity, plain and
//! rounded, scaled by 1, 4 and 16; 200 seeded fills of large random
//! curves; generated scenes at several seeds; every fill of the resvg
//! corpus (skipped with a note when it is absent, unless
//! `SPINEXT_REQUIRE_CORPUS` is set); the prepare fixtures and examples of
//! check 1 with its error cases; and fills that fail R21 midway through a
//! subpath. Each test prints the totals it covered.
//!
//! Every test is ignored until step rs1 lands (its builder removes the
//! `#[ignore]` lines); run them with `--ignored`.

use std::io::Write;
use std::sync::{Arc, OnceLock};

use spinext_core::limits::{MAX_SEGMENTS_PER_FILL, SUBPIXELS_PER_PIXEL};
use spinext_core::{
    Error, Fill, FillRule, Path, PathCommand, PathGrammarError, Point, PreparedFill, Preparer,
    SurfaceSize, Transform, prepare,
};
use spinext_testkit::corpus;
use spinext_testkit::fixtures::{self, examples};
use spinext_testkit::generate::{self, Options};
use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
use spinext_testkit::prepare_reference;
use spinext_testkit::rng::Rng;
use spinext_testkit::{conformance, scene};

type Prepared = Result<PreparedFill, Error>;

/// A failing fill: its name, the fill, the oracle's error, and whether it
/// is one of the costly R21 failures.
type Failing = (String, Arc<Fill>, Prepared, bool);

/// Writes to the stderr handle directly, so the test harness does not
/// capture it and every run shows the reach of each test.
fn note(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

// ------------------------------------------------------------------ inputs

/// One family of inputs, with the oracle's result for each fill.
struct Family {
    name: &'static str,
    fills: Vec<(String, Arc<Fill>)>,
    expected: Vec<Prepared>,
}

impl Family {
    fn new(name: &'static str, fills: Vec<(String, Arc<Fill>)>) -> Self {
        let expected = fills.iter().map(|(_, f)| prepare_reference(f)).collect();
        Self {
            name,
            fills,
            expected,
        }
    }
}

fn scaled(t: Transform, s: f64) -> Transform {
    Transform::new(t.m00 * s, t.m01 * s, t.m10 * s, t.m11 * s)
}

/// The multi-app scene (the timing harness's: [`Config::default`] at
/// each granularity), plain and with rounded windows, with every fill's
/// transform scaled by 1, 4 and 16.
fn multiapp_fills() -> Vec<(String, Arc<Fill>)> {
    let mut out = Vec::new();
    for g in Granularity::ALL {
        for rounded in [false, true] {
            let mut app = MultiApp::new(Config {
                granularity: g,
                ..Config::default()
            })
            .expect("synthetic glyphs need no font");
            app.set_window_radius(rounded.then_some(WINDOW_RADIUS));
            let desc = app.scene().0;
            for s in [1.0, 4.0, 16.0] {
                for (id, fill) in &desc.fills {
                    let mut f = (**fill).clone();
                    f.transform = scaled(f.transform, s);
                    out.push((
                        format!("multiapp {g:?} rounded {rounded} scale {s} {id:?}"),
                        Arc::new(f),
                    ));
                }
            }
        }
    }
    out
}

fn random_point(rng: &mut Rng) -> Point {
    Point::new(
        rng.uniform(-30_000.0, 30_000.0),
        rng.uniform(-30_000.0, 30_000.0),
    )
}

/// 200 seeded fills, each a move then 20 cubics and 20 quadratics in a
/// seeded order, every point anywhere in ±30,000 px: the profile's set.
fn random_curve_fills() -> Vec<(String, Arc<Fill>)> {
    (0..200u64)
        .map(|i| {
            let mut rng = Rng::new(0x0011_0000 + i);
            let mut kinds: Vec<bool> = (0..40).map(|k| k < 20).collect();
            rng.shuffle(&mut kinds);
            let mut path = Path::new();
            let start = random_point(&mut rng);
            path.move_to(start.x, start.y);
            for cubic in kinds {
                if cubic {
                    let (c1, c2, p) = (
                        random_point(&mut rng),
                        random_point(&mut rng),
                        random_point(&mut rng),
                    );
                    path.cubic_to(c1, c2, p);
                } else {
                    let (c, p) = (random_point(&mut rng), random_point(&mut rng));
                    path.quad_to(c, p);
                }
            }
            if i % 2 == 0 {
                path.close();
            }
            let rule = if i % 3 == 0 {
                FillRule::EvenOdd
            } else {
                FillRule::NonZero
            };
            let fill = Fill {
                path,
                rule,
                transform: Transform::IDENTITY,
            };
            (format!("random curves {i}"), Arc::new(fill))
        })
        .collect()
}

/// `testkit::generate`'s scenes at 16 seeds, with and without clips, and
/// its fills at 4 seeds.
fn generated_fills() -> Vec<(String, Arc<Fill>)> {
    let size = SurfaceSize::new(320, 240);
    let mut out = Vec::new();
    for seed in 1..=16u64 {
        for clips in [false, true] {
            let desc = generate::scene_with(seed, size, Options { clips });
            for (id, fill) in desc.fills {
                out.push((format!("generated scene {seed} clips {clips} {id:?}"), fill));
            }
        }
    }
    for seed in [7u64, 0x5E9_0001, 0xC0FFEE, 99] {
        for (id, fill) in generate::fills(seed, size, 64) {
            out.push((format!("generated fills {seed} {id:?}"), Arc::new(fill)));
        }
    }
    out
}

/// Every fill of every manifest entry of the corpus; `None` (with a
/// printed note) when the corpus is absent and not required.
fn corpus_fills() -> Option<Vec<(String, Arc<Fill>)>> {
    let dir = corpus::corpus_tests_dir();
    if !dir.is_dir() {
        if conformance::corpus_required() {
            panic!(
                "resvg corpus absent and {} is set; {}",
                conformance::REQUIRE_CORPUS_VAR,
                corpus::FETCH_HINT
            );
        }
        note(&format!(
            "SKIPPED: prepare_restructure corpus fills: resvg corpus absent; {}",
            corpus::FETCH_HINT
        ));
        return None;
    }
    let manifest = std::fs::read_to_string(corpus::manifest_path()).expect("corpus manifest");
    let mut out = Vec::new();
    for rel in corpus::manifest_entries(&manifest) {
        let svg = corpus::load_svg(&dir.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        for (id, fill) in scene::from_corpus(&svg).fills {
            out.push((format!("corpus {rel} {id:?}"), fill));
        }
    }
    Some(out)
}

fn fill_of(commands: Vec<PathCommand>, transform: Transform) -> Fill {
    Fill {
        path: Path { commands },
        rule: FillRule::NonZero,
        transform,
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

/// The error cases of check 1 (`conformance/preparation.rs`'s
/// `error_cases`, which is private, written out again), with the error
/// each must raise.
fn check_1_error_cases() -> Vec<(String, Fill, Error)> {
    let mut out = Vec::new();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for entry in 0..4 {
            let mut m = [1.0, 0.0, 0.0, 1.0];
            m[entry] = bad;
            out.push((
                format!("R17 transform entry {entry} is {bad}"),
                Fill {
                    path: triangle(),
                    rule: FillRule::NonZero,
                    transform: Transform::new(m[0], m[1], m[2], m[3]),
                },
                Error::NonFiniteTransform,
            ));
        }
    }
    let o = Point::new(0.0, 0.0);
    let point_cases: [(&str, Vec<PathCommand>, usize); 6] = [
        (
            "R17 NaN MoveTo",
            vec![PathCommand::MoveTo(Point::new(f64::NAN, 0.0))],
            0,
        ),
        (
            "R17 infinite LineTo",
            vec![
                PathCommand::MoveTo(o),
                PathCommand::LineTo(Point::new(0.0, f64::INFINITY)),
            ],
            1,
        ),
        (
            "R17 32·x overflows",
            vec![
                PathCommand::MoveTo(o),
                PathCommand::LineTo(Point::new(1e308, 1.0)),
            ],
            1,
        ),
        (
            "R17 just past 2^15 px",
            vec![
                PathCommand::MoveTo(o),
                PathCommand::LineTo(Point::new(1.0, 0.0)),
                PathCommand::LineTo(Point::new(0.0, -f64::from_bits(32768f64.to_bits() + 1))),
            ],
            2,
        ),
        (
            "R17 quadratic control point",
            vec![
                PathCommand::MoveTo(o),
                PathCommand::QuadTo(Point::new(40000.0, 0.0), Point::new(0.0, 1.0)),
            ],
            1,
        ),
        (
            "R17 cubic control point",
            vec![
                PathCommand::MoveTo(o),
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
            fill_of(commands, Transform::IDENTITY),
            Error::ControlPointOutOfRange { command },
        ));
    }
    let with = |f: &dyn Fn(&mut Path)| {
        let mut p = triangle();
        f(&mut p);
        Fill {
            path: p,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        }
    };
    let after_close = Error::PathGrammar {
        command: 4,
        error: PathGrammarError::CommandAfterClose,
    };
    out.push((
        "R9 LineTo after Close".to_owned(),
        with(&|p| {
            p.line_to(1.0, 1.0);
        }),
        after_close,
    ));
    out.push((
        "R9 Close after Close".to_owned(),
        with(&|p| {
            p.close();
        }),
        after_close,
    ));
    let mut p = Path::new();
    p.quad_to(Point::new(1.0, 1.0), Point::new(2.0, 0.0));
    out.push((
        "R9 drawing first".to_owned(),
        Fill {
            path: p,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        },
        Error::PathGrammar {
            command: 0,
            error: PathGrammarError::DrawingWithoutMoveTo,
        },
    ));
    let mut p = Path::new();
    p.close().move_to(0.0, 0.0);
    out.push((
        "R9 Close first".to_owned(),
        Fill {
            path: p,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        },
        Error::PathGrammar {
            command: 0,
            error: PathGrammarError::CloseWithoutMoveTo,
        },
    ));
    out
}

/// Check 1's R21 shape: one subpath of `n` distinct vertices, `n`
/// segments.
fn many_segments(n: usize) -> Fill {
    let sub = f64::from(SUBPIXELS_PER_PIXEL);
    let commands = (0..n)
        .map(|k| {
            let p = Point::new((k % 1000) as f64 / sub, (k / 1000) as f64 / sub);
            if k == 0 {
                PathCommand::MoveTo(p)
            } else {
                PathCommand::LineTo(p)
            }
        })
        .collect();
    fill_of(commands, Transform::IDENTITY)
}

/// A long path that fails R17 at its last command, so that the first
/// pass stops with its command scratch nearly full.
fn late_r17_failure() -> Fill {
    let mut path = Path::new();
    path.move_to(0.0, 0.0);
    for k in 0..5000 {
        path.line_to(f64::from(k % 97), f64::from(k % 89));
    }
    path.quad_to(Point::new(1.0, 2.0), Point::new(f64::NAN, 3.0));
    Fill {
        path,
        rule: FillRule::EvenOdd,
        transform: Transform::scale(3.0),
    }
}

/// Fills that fail R21 midway through a subpath: inside a run of lines
/// in a second subpath (counting the first's segments), inside a cubic
/// and inside a quadratic, and at a subpath's closing segment.
fn r21_failures() -> Vec<(String, Fill)> {
    let sub = f64::from(SUBPIXELS_PER_PIXEL);
    let mut out = Vec::new();

    // A closed subpath of 3000 segments, then an open one of 2^20
    // distinct vertices: the limit is passed among the second's lines.
    let mut path = Path::new();
    for k in 0..3000 {
        let p = (f64::from(k % 1000) / sub, f64::from(k / 1000) / sub);
        if k == 0 {
            path.move_to(p.0, p.1);
        } else {
            path.line_to(p.0, p.1);
        }
    }
    path.close();
    for k in 0..MAX_SEGMENTS_PER_FILL {
        let p = ((k % 1000) as f64 / sub, 100.0 + (k / 1000) as f64 / sub);
        if k == 0 {
            path.move_to(p.0, p.1);
        } else {
            path.line_to(p.0, p.1);
        }
    }
    out.push((
        "R21 inside the lines of a second subpath".to_owned(),
        Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        },
    ));

    // Cubics across R17's range (as `r21_stops_at_the_limit`), after a
    // short closed subpath; 800 of them pass the limit inside one.
    let e = 32768.0;
    let mut path = triangle();
    path.move_to(-e, -e);
    for k in 0..800 {
        let s = if k % 2 == 0 { 1.0 } else { -1.0 };
        path.cubic_to(
            Point::new(s * e, s * e * 0.5),
            Point::new(-s * e, -s * e),
            Point::new(s * e * 0.75, s * e),
        );
    }
    out.push((
        "R21 inside a cubic".to_owned(),
        Fill {
            path,
            rule: FillRule::EvenOdd,
            transform: Transform::IDENTITY,
        },
    ));

    // Quadratics that zig-zag across the range, each about 500 segments.
    let mut path = Path::new();
    path.move_to(-e, 0.0);
    for k in 0..2600 {
        let s = if k % 2 == 0 { 1.0 } else { -1.0 };
        path.quad_to(Point::new(0.0, s * e), Point::new(-s * e, 0.0));
    }
    out.push((
        "R21 inside a quadratic".to_owned(),
        Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        },
    ));

    // 2^20 + 1 vertices: the open segments reach the limit and the
    // closing segment passes it.
    out.push((
        "R21 at the closing segment".to_owned(),
        many_segments(MAX_SEGMENTS_PER_FILL + 1),
    ));
    out
}

/// Check 1's inputs: the prepare fixtures, the examples, R19's cubic, the
/// error cases, R21 on both sides; plus the R21 failures midway through a
/// subpath and a late R17 failure.
fn check_1_fills() -> Vec<(String, Arc<Fill>)> {
    let mut out = Vec::new();
    for case in fixtures::prepare_cases() {
        out.push((
            format!("fixture {}", case.name),
            Arc::new(case.fill.clone()),
        ));
    }
    for ex in examples::prepare_examples() {
        out.push((format!("example {}", ex.name), Arc::new(ex.fill)));
    }
    out.push((
        "example R19 cubic".to_owned(),
        Arc::new(examples::r19_cubic().0),
    ));
    for (name, fill, _) in check_1_error_cases() {
        out.push((name, Arc::new(fill)));
    }
    out.push((
        "R21 exactly 2^20 segments".to_owned(),
        Arc::new(many_segments(MAX_SEGMENTS_PER_FILL)),
    ));
    for (name, fill) in r21_failures() {
        out.push((name, Arc::new(fill)));
    }
    out.push((
        "R17 at the last command".to_owned(),
        Arc::new(late_r17_failure()),
    ));
    out
}

/// Every family, built once per test binary.
fn families() -> &'static [Family] {
    static FAMILIES: OnceLock<Vec<Family>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut out = vec![
            Family::new("multiapp", multiapp_fills()),
            Family::new("random curves", random_curve_fills()),
            Family::new("generated", generated_fills()),
            Family::new("check 1 and R21", check_1_fills()),
        ];
        if let Some(fills) = corpus_fills() {
            out.push(Family::new("corpus", fills));
        }
        out
    })
}

fn family(name: &str) -> Option<&'static Family> {
    families().iter().find(|f| f.name == name)
}

/// The failing fills a reused `Preparer` meets between good ones: check
/// 1's error cases, the late R17 failure, and the R21 failures midway
/// through a subpath, each with the oracle's error.
fn failing_fills() -> &'static [Failing] {
    static FAILING: OnceLock<Vec<Failing>> = OnceLock::new();
    FAILING.get_or_init(|| {
        let mut out: Vec<(String, Arc<Fill>, bool)> = check_1_error_cases()
            .into_iter()
            .map(|(name, fill, _)| (name, Arc::new(fill), false))
            .collect();
        out.push((
            "R17 at the last command".to_owned(),
            Arc::new(late_r17_failure()),
            false,
        ));
        for (name, fill) in r21_failures() {
            out.push((name, Arc::new(fill), true));
        }
        out.into_iter()
            .map(|(name, fill, r21)| {
                let want = prepare_reference(&fill);
                assert!(want.is_err(), "{name} must fail");
                (name, fill, want, r21)
            })
            .collect()
    })
}

// ------------------------------------------------------------- comparison

/// Totals a test covered, and the mismatches it found.
#[derive(Default)]
struct Tally {
    fills: usize,
    segments: usize,
    errors: usize,
    mismatches: Vec<String>,
}

impl Tally {
    /// Compares `got` with the oracle's `want`, segments in order and
    /// coordinates exactly, errors by value.
    fn compare(&mut self, path: &str, name: &str, want: &Prepared, got: &Prepared) {
        self.fills += 1;
        match want {
            Ok(w) => self.segments += w.segments.len(),
            Err(_) => self.errors += 1,
        }
        let diff = match (want, got) {
            (Ok(w), Ok(g)) => {
                if w.rule != g.rule {
                    Some(format!("rule {:?}, got {:?}", w.rule, g.rule))
                } else if let Some(i) = w.segments.iter().zip(&g.segments).position(|(a, b)| a != b)
                {
                    Some(format!(
                        "segment {i}: {:?}, got {:?}",
                        w.segments[i], g.segments[i]
                    ))
                } else if w.segments.len() != g.segments.len() {
                    Some(format!(
                        "{} segments, got {}",
                        w.segments.len(),
                        g.segments.len()
                    ))
                } else {
                    None
                }
            }
            (Err(w), Err(g)) => (w != g).then(|| format!("error {w:?}, got {g:?}")),
            (Ok(w), Err(g)) => Some(format!("{} segments, got error {g:?}", w.segments.len())),
            (Err(w), Ok(g)) => Some(format!("error {w:?}, got {} segments", g.segments.len())),
        };
        if let Some(d) = diff {
            self.mismatches.push(format!("{path}: {name}: {d}"));
        }
    }

    /// Prints the totals and panics if anything differed.
    #[track_caller]
    fn finish(self, test: &str) {
        note(&format!(
            "{test}: {} fills, {} segments, {} errors compared; {} mismatches",
            self.fills,
            self.segments,
            self.errors,
            self.mismatches.len()
        ));
        assert!(
            self.mismatches.is_empty(),
            "{test}: {} mismatches with prepare_reference, first:\n{}",
            self.mismatches.len(),
            self.mismatches
                .iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

/// Every (family, index) pair, in family order.
fn all_inputs() -> Vec<(&'static Family, usize)> {
    families()
        .iter()
        .flat_map(|f| (0..f.fills.len()).map(move |i| (f, i)))
        .collect()
}

fn one_shot(test: &str, family_name: &str) {
    let Some(fam) = family(family_name) else {
        note(&format!("SKIPPED: {test}: no {family_name} inputs"));
        return;
    };
    let mut tally = Tally::default();
    for ((name, fill), want) in fam.fills.iter().zip(&fam.expected) {
        tally.compare("prepare", name, want, &prepare(fill));
    }
    tally.finish(test);
}

// ------------------------------------------------------------------ tests

#[test]
#[ignore = "rs1"]
fn one_shot_matches_reference_multiapp() {
    one_shot("one_shot_matches_reference_multiapp", "multiapp");
}

#[test]
#[ignore = "rs1"]
fn one_shot_matches_reference_random_curves() {
    one_shot("one_shot_matches_reference_random_curves", "random curves");
}

#[test]
#[ignore = "rs1"]
fn one_shot_matches_reference_generated() {
    one_shot("one_shot_matches_reference_generated", "generated");
}

#[test]
#[ignore = "rs1"]
fn one_shot_matches_reference_corpus() {
    one_shot("one_shot_matches_reference_corpus", "corpus");
}

/// Check 1's fills, its error cases among them, and the R21 failures
/// midway through a subpath. The error cases' errors are also checked
/// against the values check 1 expects, so the oracle is pinned to them.
#[test]
#[ignore = "rs1"]
fn one_shot_matches_reference_check_1_and_r21() {
    let test = "one_shot_matches_reference_check_1_and_r21";
    for (name, fill, error) in check_1_error_cases() {
        assert_eq!(prepare_reference(&fill), Err(error), "{name}");
    }
    for case in fixtures::prepare_cases() {
        let got = prepare_reference(&case.fill).map(|p| p.segments);
        // The fixtures' segments are compared as a multiset by check 1;
        // here the oracle's order is today's, so sort both.
        let sorted = |r: Result<Vec<_>, Error>| {
            r.map(|mut v| {
                v.sort_unstable_by_key(|s: &spinext_core::Segment| (s.x0, s.y0, s.x1, s.y1));
                v
            })
        };
        assert_eq!(sorted(got), sorted(case.expected.clone()), "{}", case.name);
    }
    for (name, _, want, _) in failing_fills() {
        if name.starts_with("R21") {
            assert_eq!(
                want,
                &Err(Error::TooManySegments {
                    count: MAX_SEGMENTS_PER_FILL + 1
                }),
                "{name}"
            );
        }
    }
    one_shot(test, "check 1 and R21");
}

/// One `Preparer` over every input in order, reversed, and shuffled
/// (seeded).
#[test]
#[ignore = "rs1"]
fn preparer_reused_in_order_reversed_and_shuffled() {
    let test = "preparer_reused_in_order_reversed_and_shuffled";
    let forward = all_inputs();
    let mut reversed = forward.clone();
    reversed.reverse();
    let mut shuffled = forward.clone();
    Rng::new(0x0011_5EED).shuffle(&mut shuffled);
    let mut tally = Tally::default();
    for (label, order) in [
        ("in order", &forward),
        ("reversed", &reversed),
        ("shuffled", &shuffled),
    ] {
        let mut preparer = Preparer::new();
        for &(fam, i) in order {
            let got = preparer.prepare(&fam.fills[i].1);
            tally.compare(label, &fam.fills[i].0, &fam.expected[i], &got);
        }
    }
    tally.finish(test);
}

/// The same, with a failing fill before each good one: check 1's errors
/// and a late R17 failure in rotation, and one of the R21 failures
/// midway through a subpath before every 64th fill (each stops with
/// about 2^20 vertices or segments held).
#[test]
#[ignore = "rs1"]
fn preparer_reused_with_a_failure_before_each_fill() {
    let test = "preparer_reused_with_a_failure_before_each_fill";
    let forward = all_inputs();
    let mut reversed = forward.clone();
    reversed.reverse();
    let mut shuffled = forward.clone();
    Rng::new(0x0011_FA11).shuffle(&mut shuffled);
    let failing = failing_fills();
    let cheap: Vec<_> = failing.iter().filter(|f| !f.3).collect();
    let r21: Vec<_> = failing.iter().filter(|f| f.3).collect();
    let mut tally = Tally::default();
    for (label, order) in [
        ("in order after a failure", &forward),
        ("reversed after a failure", &reversed),
        ("shuffled after a failure", &shuffled),
    ] {
        let mut preparer = Preparer::new();
        for (k, &(fam, i)) in order.iter().enumerate() {
            let (name, fill, want, _) = if k % 64 == 0 {
                r21[(k / 64) % r21.len()]
            } else {
                cheap[k % cheap.len()]
            };
            tally.compare(label, name, want, &preparer.prepare(fill));
            let got = preparer.prepare(&fam.fills[i].1);
            tally.compare(label, &fam.fills[i].0, &fam.expected[i], &got);
        }
    }
    tally.finish(test);
}

/// `release_scratch` between fills: before every other good fill, after
/// each R21 failure, and on a new `Preparer` before its first fill.
#[test]
#[ignore = "rs1"]
fn preparer_after_release_scratch() {
    let test = "preparer_after_release_scratch";
    let mut tally = Tally::default();
    let mut preparer = Preparer::new();
    preparer.release_scratch();
    for (k, (fam, i)) in all_inputs().into_iter().enumerate() {
        if k % 2 == 0 {
            preparer.release_scratch();
        }
        let got = preparer.prepare(&fam.fills[i].1);
        tally.compare("after release", &fam.fills[i].0, &fam.expected[i], &got);
    }
    for (name, fill, want, _) in failing_fills() {
        tally.compare("failure", name, want, &preparer.prepare(fill));
        preparer.release_scratch();
        let fam = family("random curves").expect("random curves");
        let got = preparer.prepare(&fam.fills[0].1);
        tally.compare(
            "after failure and release",
            &fam.fills[0].0,
            &fam.expected[0],
            &got,
        );
    }
    tally.finish(test);
}

/// design/011 step rs1 item 5: on success the output's capacity is at
/// least its length and, unless the length is 0, under twice it; checked
/// on the one-shot `prepare` and on a reused `Preparer`. Before rs1 the
/// segment list grows by doubling from a minimum size, so many fills fail
/// this; the test reports how many.
#[test]
#[ignore = "rs1"]
fn capacity_is_under_twice_the_length() {
    let test = "capacity_is_under_twice_the_length";
    let (mut fills, mut segments, mut over) = (0usize, 0usize, Vec::new());
    let mut preparer = Preparer::new();
    for (fam, i) in all_inputs() {
        let fill = &fam.fills[i].1;
        for (path, got) in [
            ("prepare", prepare(fill)),
            ("Preparer", preparer.prepare(fill)),
        ] {
            let Ok(got) = got else { continue };
            let (len, cap) = (got.segments.len(), got.segments.capacity());
            fills += 1;
            segments += len;
            assert!(cap >= len);
            if len != 0 && cap >= 2 * len {
                over.push(format!(
                    "{path}: {}: length {len}, capacity {cap}",
                    fam.fills[i].0
                ));
            }
        }
    }
    note(&format!(
        "{test}: {fills} successful results, {segments} segments; {} with capacity ≥ 2 × length",
        over.len()
    ));
    assert!(
        over.is_empty(),
        "{test}: {} of {fills} results have capacity ≥ 2 × length, first:\n{}",
        over.len(),
        over.iter().take(10).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// The oracle passes check 1 itself, through the conformance suite's
/// entry (it is a `PrepareFn`).
#[test]
#[ignore = "rs1"]
fn reference_passes_check_1() {
    let report = conformance::check_preparation(prepare_reference);
    note(&format!(
        "reference_passes_check_1: {} check 1 cases",
        report
            .summary(conformance::Check::Preparation)
            .map_or(0, |s| s.cases)
    ));
    conformance::assert_conforms(&report);
}
