// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The conformance suite must be able to fail: every check reports
//! failures, naming the right rules, against deliberately wrong fakes.
//! It must also be able to pass: fakes that are right as far as a check
//! can see pass it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use spinext_core::limits::{
    MAX_CONTROL_POINT_SUBPIXELS, MAX_SEGMENTS_PER_FILL, SUBPIXELS_PER_PIXEL,
};
use spinext_core::{
    Color, Error, Fill, FillRule, Frame, PathCommand, Point, PreparedFill, RasterId, RasterValue,
    Rect, Renderer, Segment, Target, TileSize, in_written_set, validate_path,
    validate_prepared_fill, validate_render,
};
use spinext_testkit::conformance::{self, Check, Report};
use spinext_testkit::exact_area;
use spinext_testkit::fixtures::{self, examples};

/// Subpixels per pixel, as a float.
const SUB: f64 = SUBPIXELS_PER_PIXEL as f64;

/// Validates everything, keeps a wrong raster value (one unit of cover at
/// each segment's start pixel) and renders the background over the whole
/// target, ignoring instances and damage.
#[derive(Default)]
struct BackgroundEverywhere {
    next: u32,
    rasters: BTreeMap<RasterId, RasterValue>,
}

impl Renderer for BackgroundEverywhere {
    fn name(&self) -> &str {
        "background-everywhere"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        let value = fill
            .segments
            .iter()
            .map(|s| {
                (
                    s.x0.div_euclid(SUBPIXELS_PER_PIXEL),
                    s.y0.div_euclid(SUBPIXELS_PER_PIXEL),
                    1,
                    0,
                )
            })
            .collect();
        let id = RasterId(self.next);
        self.next += 1;
        self.rasters.insert(id, value);
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.rasters
            .remove(&raster)
            .map(|_| ())
            .ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.rasters
            .get(&raster)
            .cloned()
            .ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })
    }

    fn render(&mut self, frame: &Frame, _tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))?;
        *target = Target::filled(target.size(), frame.background);
        Ok(())
    }
}

/// [`BackgroundEverywhere`], except that a render writes the background
/// over the whole target before validating, so a frame in error leaves
/// the target changed.
#[derive(Default)]
struct WritesBeforeFailing(BackgroundEverywhere);

impl Renderer for WritesBeforeFailing {
    fn name(&self) -> &str {
        "writes-before-failing"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.0.rasterize(fill)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.0.release(raster)
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.0.raster_value(raster)
    }

    fn render(&mut self, frame: &Frame, _tile: TileSize, target: &mut Target) -> Result<(), Error> {
        *target = Target::filled(target.size(), frame.background);
        validate_render(frame, target, |id| self.0.rasters.contains_key(&id))
    }
}

/// Validates nothing, returns empty raster values and never writes the
/// target.
#[derive(Default)]
struct EmptyRasters {
    next: u32,
    held: BTreeSet<RasterId>,
}

impl Renderer for EmptyRasters {
    fn name(&self) -> &str {
        "empty-rasters"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = RasterId(self.next);
        self.next += 1;
        self.held.insert(id);
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.held.remove(&raster);
        Ok(())
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        Ok(RasterValue::new())
    }

    fn render(
        &mut self,
        _frame: &Frame,
        _tile: TileSize,
        _target: &mut Target,
    ) -> Result<(), Error> {
        Ok(())
    }
}

/// Returns no segments for every fill.
fn prepare_nothing(fill: &Fill) -> Result<PreparedFill, Error> {
    Ok(PreparedFill {
        segments: Vec::new(),
        rule: fill.rule,
    })
}

/// Asserts that `report` ran `check` on some cases, found failures, and
/// that its failures name every rule in `must` and only rules in `may`
/// (which includes `must`).
#[track_caller]
fn assert_fails(report: &Report, check: Check, must: &[&str], may: &[&str]) {
    let summary = report.summary(check).expect("check ran");
    assert!(summary.cases > 0, "{check:?} ran no cases");
    assert!(summary.failures > 0, "{check:?} found no failure\n{report}");
    let rules: BTreeSet<&str> = report.failures_of(check).map(|f| f.rule).collect();
    for rule in must {
        assert!(
            rules.contains(rule),
            "{check:?}: no {rule} failure in {rules:?}"
        );
    }
    for rule in &rules {
        assert!(
            must.contains(rule) || may.contains(rule),
            "{check:?}: unexpected rule {rule}\n{report}"
        );
    }
    for f in report.failures_of(check) {
        assert!(!f.case.is_empty() && !f.expected.is_empty() && !f.actual.is_empty());
    }
}

#[test]
fn check_1_preparation_fails_on_wrong_preparation() {
    let report = conformance::check_preparation(prepare_nothing);
    assert_fails(
        &report,
        Check::Preparation,
        &["R9", "R17", "R18", "R19", "R20", "R21"],
        &[],
    );
}

/// Prepares as [`prepare_from_fixtures`], except that every preparation
/// example's fill gets one wrong segment.
fn prepare_examples_wrongly(fill: &Fill) -> Result<PreparedFill, Error> {
    if examples::prepare_examples().iter().any(|e| e.fill == *fill) {
        return Ok(PreparedFill {
            segments: vec![Segment::new(0, 0, 1, 0)],
            rule: fill.rule,
        });
    }
    prepare_from_fixtures(fill)
}

#[test]
fn check_1_preparation_names_each_example_by_its_rule() {
    let report = conformance::check_preparation(prepare_examples_wrongly);
    let rule_of = |case: &str| {
        report
            .failures_of(Check::Preparation)
            .find(|f| f.case == case)
            .map(|f| f.rule)
    };
    assert_eq!(rule_of("example R19 quadratic"), Some("R19"), "{report}");
    assert_eq!(
        rule_of("example R22 singular transform"),
        Some("R22"),
        "{report}"
    );
}

#[test]
fn check_2_raster_values_fails_on_fakes() {
    let report = conformance::check_raster_values(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::RasterValues, &["R29", "R32", "R33"], &[]);
    let report = conformance::check_raster_values(&mut EmptyRasters::default());
    assert_fails(
        &report,
        Check::RasterValues,
        &["R29", "R32", "R33", "R7"],
        &[],
    );
}

#[test]
fn check_3_p1_fails_on_fakes() {
    let report = conformance::check_p1_order(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::P1Order, &["P1"], &[]);
    let report = conformance::check_p1_order(&mut EmptyRasters::default());
    assert_fails(&report, Check::P1Order, &["P1"], &[]);
}

#[test]
fn check_4_p2_fails_on_fakes() {
    let report = conformance::check_p2_translation(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::P2Translation, &["P2"], &[]);
    let report = conformance::check_p2_translation(&mut EmptyRasters::default());
    assert_fails(&report, Check::P2Translation, &["P2"], &[]);
}

#[test]
fn check_5_p3_r35_fails_on_fakes() {
    let report = conformance::check_p3_r35_coverage(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::P3R35Coverage, &["P3", "R35"], &[]);
    let report = conformance::check_p3_r35_coverage(&mut EmptyRasters::default());
    assert_fails(&report, Check::P3R35Coverage, &["R35"], &[]);
}

#[test]
fn check_6_p4_fails_on_fakes() {
    let report = conformance::check_p4_shared_edges(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::P4SharedEdges, &["P4"], &[]);
    let report = conformance::check_p4_shared_edges(&mut EmptyRasters::default());
    assert_fails(&report, Check::P4SharedEdges, &["P4"], &[]);
}

#[test]
fn check_7_r36_fails_on_fakes() {
    let report =
        conformance::check_r36_accuracy(prepare_nothing, &mut BackgroundEverywhere::default());
    assert_fails(&report, Check::R36Accuracy, &["R36"], &[]);
    let report = conformance::check_r36_accuracy(prepare_nothing, &mut EmptyRasters::default());
    assert_fails(&report, Check::R36Accuracy, &["R36"], &[]);
}

#[test]
fn check_8_frames_fails_on_fakes() {
    let report = conformance::check_frames(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::Frames, &["R40", "R41"], &[]);
    let report = conformance::check_frames(&mut EmptyRasters::default());
    assert_fails(
        &report,
        Check::Frames,
        &["R40", "R41", "R5", "R7", "R12", "R13", "R14", "R15", "R16"],
        &[],
    );
}

#[test]
fn check_8_frames_fails_on_a_renderer_that_writes_before_failing() {
    let report = conformance::check_frames(&mut WritesBeforeFailing::default());
    assert_fails(&report, Check::Frames, &["R7"], &["R40", "R41"]);
    assert!(
        report
            .failures_of(Check::Frames)
            .any(|f| f.rule == "R7" && f.expected == "target unchanged after an error"),
        "{report}"
    );
}

/// Check 8 fails a renderer that hands out a released id again. Its four
/// insertions into the released set (fixtures, examples, depth limit and
/// errors) are covered together, not one by one, because the fake
/// recycles ids across sections.
#[test]
fn check_8_frames_fails_on_a_renderer_that_reuses_ids() {
    const CASE: &str = "a raster made after a release";
    for fault in [BoxFault::ReusesIds, BoxFault::ReusesOldestId] {
        let report = conformance::check_frames(&mut BoxPainter::new(fault));
        assert_fails(&report, Check::Frames, &["R16"], &["R40", "R41"]);
        assert!(
            report
                .failures_of(Check::Frames)
                .any(|f| f.rule == "R16" && f.case == CASE),
            "{fault:?}: {report}"
        );
    }
    // The same fake with fresh ids passes that case.
    let mut r = BoxPainter::new(BoxFault::None);
    let report = conformance::check_frames(&mut r);
    assert!(
        report.failures_of(Check::Frames).all(|f| f.rule != "R16"),
        "{report}"
    );
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes.keys());
}

#[test]
fn check_9_damage_fails_on_fakes() {
    let report = conformance::check_damage(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::Damage, &["R44", "R43"], &[]);
    let report = conformance::check_damage(&mut EmptyRasters::default());
    assert_fails(&report, Check::Damage, &["R43"], &["R44"]);
}

#[test]
fn check_10_reuse_fails_on_fakes() {
    let report = conformance::check_reuse(&mut BackgroundEverywhere::default());
    assert_fails(&report, Check::Reuse, &["R46", "P2"], &[]);
    let report = conformance::check_reuse(&mut EmptyRasters::default());
    assert_fails(&report, Check::Reuse, &["R46", "P2"], &[]);
}

/// Check 14 against the simple fakes. Its tests against wrong compositors
/// are in `spinext-cpu/tests/conformance.rs`, since they need `cpu`'s
/// rasters.
#[test]
fn check_14_clipped_frames_fails_on_fakes() {
    let mut r = BackgroundEverywhere::default();
    let report = conformance::check_clipped_frames(spinext_core::prepare, &mut r);
    assert_fails(&report, Check::ClippedFrames, &["R48", "R44"], &[]);
    assert!(r.rasters.is_empty(), "still held: {:?}", r.rasters.keys());
    // Validates nothing: the clip errors are not returned.
    let mut r = EmptyRasters::default();
    let report = conformance::check_clipped_frames(spinext_core::prepare, &mut r);
    assert_fails(
        &report,
        Check::ClippedFrames,
        &["R48", "R44", "R13", "R7"],
        &[],
    );
    assert!(r.held.is_empty(), "still held: {:?}", r.held);
}

/// Round to the subpixel grid as R20 does: nearest, ties toward +∞.
fn round_subpixel(v: f64) -> i32 {
    let s = v * SUB;
    let r = s.floor();
    (if s - r >= 0.5 { r + 1.0 } else { r }) as i32
}

/// The point at `t` on the Bézier curve with control points `p`.
fn bezier(p: &[(f64, f64)], t: f64) -> (f64, f64) {
    let mut q = p.to_vec();
    while q.len() > 1 {
        q = q
            .windows(2)
            .map(|w| {
                (
                    w[0].0 + t * (w[1].0 - w[0].0),
                    w[0].1 + t * (w[1].1 - w[0].1),
                )
            })
            .collect();
    }
    q[0]
}

/// The number of pieces [`prepare_from_fixtures`] cuts a curve into: the
/// n that R19 states for its example cubic.
const CURVE_PIECES: usize = 9;

/// Preparation that answers from the prepare fixtures and the worked
/// examples where they have the fill, and otherwise validates as R9 and
/// R17 say, cuts each curve into [`CURVE_PIECES`] equal steps of its
/// parameter (not R19's n), rounds as R20 says, closes each subpath and
/// applies R21's limit. Right for line-only paths and for check 1's
/// cases, not for curves in general.
fn prepare_from_fixtures(fill: &Fill) -> Result<PreparedFill, Error> {
    let prepared = |segments| {
        Ok(PreparedFill {
            segments,
            rule: fill.rule,
        })
    };
    if let Some(case) = fixtures::prepare_cases().iter().find(|c| c.fill == *fill) {
        return case.expected.clone().and_then(prepared);
    }
    if let Some(ex) = examples::prepare_examples()
        .into_iter()
        .find(|e| e.fill == *fill)
    {
        return prepared(ex.segments);
    }
    validate_path(&fill.path)?;
    let m = fill.transform;
    if ![m.m00, m.m01, m.m10, m.m11].iter().all(|v| v.is_finite()) {
        return Err(Error::NonFiniteTransform);
    }
    let tr = |p: Point| ((m.m00 * p.x) + (m.m01 * p.y), (m.m10 * p.x) + (m.m11 * p.y));
    let mut subpaths: Vec<Vec<(f64, f64)>> = Vec::new();
    for (command, cmd) in fill.path.commands.iter().enumerate() {
        let controls: Vec<(f64, f64)> = match *cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => vec![tr(p)],
            PathCommand::QuadTo(c, p) => vec![tr(c), tr(p)],
            PathCommand::CubicTo(c1, c2, p) => vec![tr(c1), tr(c2), tr(p)],
            PathCommand::Close => Vec::new(),
        };
        for &(x, y) in &controls {
            let ok =
                |v: f64| (SUB * v).is_finite() && (SUB * v).abs() <= MAX_CONTROL_POINT_SUBPIXELS;
            if !ok(x) || !ok(y) {
                return Err(Error::ControlPointOutOfRange { command });
            }
        }
        match *cmd {
            PathCommand::MoveTo(_) => subpaths.push(controls),
            PathCommand::LineTo(_) => subpaths.last_mut().unwrap().extend(controls),
            PathCommand::QuadTo(..) | PathCommand::CubicTo(..) => {
                let path = subpaths.last_mut().unwrap();
                let mut p = vec![*path.last().unwrap()];
                p.extend(controls);
                for k in 1..=CURVE_PIECES {
                    path.push(bezier(&p, k as f64 / CURVE_PIECES as f64));
                }
            }
            PathCommand::Close => {}
        }
    }
    let mut segments = Vec::new();
    for path in subpaths {
        let v: Vec<(i32, i32)> = path
            .iter()
            .map(|&(x, y)| (round_subpixel(x), round_subpixel(y)))
            .collect();
        for k in 0..v.len() {
            let (a, b) = (v[k], v[(k + 1) % v.len()]);
            if a != b {
                segments.push(Segment::new(a.0, a.1, b.0, b.1));
            }
        }
    }
    if segments.len() > MAX_SEGMENTS_PER_FILL {
        return Err(Error::TooManySegments {
            count: segments.len(),
        });
    }
    prepared(segments)
}

#[test]
fn check_1_passes_a_fixture_prepare() {
    let report = conformance::check_preparation(prepare_from_fixtures);
    assert!(report.summary(Check::Preparation).unwrap().cases > 0);
    assert!(report.is_ok(), "{report}");
}

/// Whether two prepared fills have the same rule and the same segments,
/// in any order.
fn same_fill(a: &PreparedFill, b: &PreparedFill) -> bool {
    let sorted = |f: &PreparedFill| {
        let mut v: Vec<_> = f
            .segments
            .iter()
            .map(|s| (s.x0, s.y0, s.x1, s.y1))
            .collect();
        v.sort_unstable();
        v
    };
    a.rule == b.rule && sorted(a) == sorted(b)
}

/// Answers from the fixtures and nothing else. A raster's value is the
/// one the raster fixtures or section 9's examples give for its segments,
/// in any order, or empty. A render validates as `spinext-core` does and
/// then, for each instance, writes the coverage rows section 9's examples
/// state for its fill and rule, at offset (0, 0), as the instance's
/// colour times the coverage; nothing else.
#[derive(Default)]
struct FixtureRenderer {
    next: u32,
    rasters: BTreeMap<RasterId, PreparedFill>,
}

impl Renderer for FixtureRenderer {
    fn name(&self) -> &str {
        "fixture-renderer"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        let id = RasterId(self.next);
        self.next += 1;
        self.rasters.insert(id, fill.clone());
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.rasters
            .remove(&raster)
            .map(|_| ())
            .ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        let fill = self.rasters.get(&raster).ok_or(Error::UnknownRaster {
            raster,
            instance: None,
        })?;
        if let Some(case) = fixtures::raster_cases()
            .iter()
            .find(|c| same_fill(&c.fill, fill))
        {
            return Ok(case.value.clone());
        }
        Ok(examples::raster_examples()
            .into_iter()
            .find(|ex| same_fill(&ex.prepared(fill.rule), fill))
            .map_or_else(RasterValue::new, |ex| ex.value))
    }

    fn render(&mut self, frame: &Frame, _tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))?;
        let size = target.size();
        for inst in &frame.instances {
            let fill = &self.rasters[&inst.raster];
            let Some(ex) = examples::raster_examples()
                .into_iter()
                .find(|ex| same_fill(&ex.prepared(fill.rule), fill))
            else {
                continue;
            };
            for row in ex.coverage.iter().filter(|row| row.rule == fill.rule) {
                for (x, &c) in row.coverage.iter().enumerate() {
                    let (x, y) = (x as u32, row.row as u32);
                    if x < size.width && y < size.height {
                        target.set_pixel(x, y, scale(inst.color, c));
                    }
                }
            }
        }
        Ok(())
    }
}

/// A premultiplied colour times a coverage, rounded.
fn scale(color: Color, coverage: u8) -> Color {
    let s = |v: u8| ((u32::from(v) * u32::from(coverage) + 127) / 255) as u8;
    Color::new(s(color.r), s(color.g), s(color.b), s(color.a))
}

#[test]
fn checks_2_and_3_pass_a_fixture_fake() {
    let mut r = FixtureRenderer::default();
    let report = conformance::check_raster_values(&mut r);
    assert!(report.summary(Check::RasterValues).unwrap().cases > 0);
    assert!(report.is_ok(), "{report}");
    let report = conformance::check_p1_order(&mut r);
    assert!(report.summary(Check::P1Order).unwrap().cases > 0);
    assert!(report.is_ok(), "{report}");
    assert!(r.rasters.is_empty(), "still held: {:?}", r.rasters.keys());
}

#[test]
fn run_all_runs_every_check_and_assert_conforms_panics() {
    let report = conformance::run_all(prepare_nothing, &mut BackgroundEverywhere::default());
    let ran: Vec<Check> = report.summaries.iter().map(|s| s.check).collect();
    assert_eq!(ran, Check::ALL);
    assert!(!report.is_ok());
    for s in &report.summaries {
        // A renderer that always writes the background is consistent from
        // frame to frame, so the sequence check finds nothing; the corpus
        // check finds nothing when the corpus is absent and it is skipped.
        if s.check == Check::Sequences || s.skipped {
            continue;
        }
        assert!(s.failures > 0, "{:?}", s.check);
    }
    let text = report.to_string();
    assert!(text.contains("check 1 (preparation)"), "{text}");
    assert!(text.contains("check 10 (reuse)"), "{text}");
    assert!(text.contains("check 11 (sequences)"), "{text}");
    assert!(text.contains("check 12 (corpus)"), "{text}");
    let panic = std::panic::catch_unwind(|| conformance::assert_conforms(&report))
        .expect_err("assert_conforms panics on failures");
    let message = panic
        .downcast_ref::<String>()
        .expect("panic message is a String");
    assert!(message.contains("Spinext conformance"), "{message}");
    assert!(message.contains("[R40]"), "{message}");

    conformance::assert_conforms(&Report::default());
}

#[test]
fn checks_release_every_raster() {
    let mut r = EmptyRasters::default();
    let _ = conformance::run_all(prepare_nothing, &mut r);
    assert!(r.held.is_empty(), "still held: {:?}", r.held);
    let mut r = BackgroundEverywhere::default();
    let _ = conformance::check_frames(&mut r);
    let _ = conformance::check_reuse(&mut r);
    assert!(r.rasters.is_empty());
}

/// Prepares a fill as the rectangle around its control points, transformed
/// as R18 does and rounded to subpixels. Not R19 or R20, but enough for
/// [`BoxPainter`] to place something where the fill is.
fn prepare_box(fill: &Fill) -> Result<PreparedFill, Error> {
    let points = spinext_testkit::scene::transformed_points(fill);
    let Some(&(fx, fy)) = points.first() else {
        return Ok(PreparedFill {
            segments: Vec::new(),
            rule: fill.rule,
        });
    };
    let (mut x0, mut y0, mut x1, mut y1) = (fx, fy, fx, fy);
    for &(x, y) in &points {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let s = |v: f64| (v * SUB).round() as i32;
    let (x0, y0, x1, y1) = (s(x0), s(y0), s(x1), s(y1));
    Ok(PreparedFill {
        segments: vec![
            Segment::new(x0, y0, x1, y0),
            Segment::new(x1, y0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, y0),
        ],
        rule: fill.rule,
    })
}

/// How a [`BoxPainter`] is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoxFault {
    /// Not wrong: writes exactly D_T.
    None,
    /// Writes every pixel, but draws only instances whose box meets the
    /// damage.
    WholeSurfaceCulled,
    /// Draws every instance at offset (0, 0).
    IgnoresOffsets,
    /// Moves each raster right by the number of rasters made before it,
    /// modulo 3, so a rebuilt raster differs from a retained one.
    DriftingRasters,
    /// With tile size 4, draws every instance one pixel right of where
    /// the other tile sizes draw it.
    TileDependent,
    /// Moves a raster right by one pixel when an equal fill has been
    /// rasterized an odd number of times before, so a raster made a
    /// second time differs from the first.
    AlternateRasterizations,
    /// As [`BoxFault::AlternateRasterizations`], and refuses its first
    /// rasterization. Check 10's retained fixtures then record a single
    /// R46 failure, leaving room in the report for later R46 failures.
    RefusesFirstThenAlternates,
    /// Fails a render in which two instances name different rasters of
    /// equal fills, so a duplicate raster cannot stand in for its
    /// original.
    RefusesDuplicates,
    /// Covers each pixel by the exact area of the prepared segments,
    /// rounded to 0..=255. Correct coverage, so checks 5 and 7 pass it.
    ExactCover,
    /// As [`BoxFault::ExactCover`], and writes the green channel one level
    /// lower than the others where an instance is drawn, so white over
    /// transparent is not grey.
    NonGrey,
    /// As [`BoxFault::ExactCover`], and grows each raster's box by one
    /// pixel on every side with coverage 255 there, so coverage appears
    /// outside the prepared bounding box.
    OutsideBox,
    /// As [`BoxFault::ExactCover`], and then 10 levels toward 128 wherever
    /// the area is strictly between 0 and 1: off by a few levels near
    /// edges.
    OffNearEdges,
    /// Hands out the lowest id not held, so a released id is reused.
    ReusesIds,
    /// Hands out the id released longest ago, if any, so released ids
    /// are reused first in, first out.
    ReusesOldestId,
    /// As [`BoxFault::WholeSurfaceCulled`], and every render after the
    /// first n fails.
    CulledThenFails(usize),
}

/// A raster of a [`BoxPainter`].
struct BoxRaster {
    /// The fill it was made from.
    fill: PreparedFill,
    /// The pixels it can cover.
    bounds: Rect,
    /// The coverage of each pixel of `bounds`, row-major; `None` for 255
    /// everywhere.
    cover: Option<Vec<u8>>,
}

impl BoxRaster {
    fn coverage(&self, x: i32, y: i32) -> u8 {
        let b = self.bounds;
        match &self.cover {
            None => 255,
            Some(c) => c[((y - b.y0) * (b.x1 - b.x0) + (x - b.x0)) as usize],
        }
    }
}

/// A fake that is not Spinext but is consistent: a raster is the box of
/// pixels its segments span, and a render writes each pixel of D_T with
/// the colour of the topmost instance whose box, moved by its offset and
/// clipped, holds the pixel, or the background. Opacity and groups are
/// ignored. With [`BoxFault::None`] it is a renderer whose frames depend
/// only on the frame, so the sequence check must pass it.
struct BoxPainter {
    fault: BoxFault,
    made: u32,
    renders: usize,
    /// For [`BoxFault::ReusesOldestId`]: the released ids, oldest first.
    freed: VecDeque<RasterId>,
    /// For [`BoxFault::AlternateRasterizations`]: each fill rasterized,
    /// with how many times.
    rasterized: Vec<(PreparedFill, usize)>,
    boxes: BTreeMap<RasterId, BoxRaster>,
}

impl BoxPainter {
    fn new(fault: BoxFault) -> Self {
        Self {
            fault,
            made: 0,
            renders: 0,
            freed: VecDeque::new(),
            rasterized: Vec::new(),
            boxes: BTreeMap::new(),
        }
    }

    fn culls(&self) -> bool {
        matches!(
            self.fault,
            BoxFault::WholeSurfaceCulled | BoxFault::CulledThenFails(_)
        )
    }

    /// How many times a fill equal to `fill` was rasterized before; counts
    /// this time.
    fn times_before(&mut self, fill: &PreparedFill) -> usize {
        match self.rasterized.iter_mut().find(|(f, _)| f == fill) {
            Some((_, n)) => {
                *n += 1;
                *n - 1
            }
            None => {
                self.rasterized.push((fill.clone(), 1));
                0
            }
        }
    }
}

/// The coverage of every pixel of `bounds` by the exact area of `fill`'s
/// segments, rounded to 0..=255. Each segment that is not horizontal is
/// closed into a quadrilateral with a vertical edge left of `bounds`;
/// those edges cancel, so the quadrilaterals' winding numbers add up to
/// the segments' on `bounds`.
fn exact_cover(fill: &PreparedFill, bounds: Rect) -> Vec<u8> {
    let (w, h) = (
        (bounds.x1 - bounds.x0) as u32,
        (bounds.y1 - bounds.y0) as u32,
    );
    let p = |x: i32, y: i32| {
        (
            f64::from(x) / SUB - f64::from(bounds.x0),
            f64::from(y) / SUB - f64::from(bounds.y0),
        )
    };
    let quads: Vec<[(f64, f64); 4]> = fill
        .segments
        .iter()
        .filter(|s| s.y0 != s.y1)
        .map(|s| {
            let (a, b) = (p(s.x0, s.y0), p(s.x1, s.y1));
            [a, b, (-1.0, b.1), (-1.0, a.1)]
        })
        .collect();
    let rule = match fill.rule {
        FillRule::NonZero => exact_area::FillRule::NonZero,
        FillRule::EvenOdd => exact_area::FillRule::EvenOdd,
    };
    let area = exact_area::exact_area(&quads, rule, w, h).expect("the oracle accepts the fill");
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            out.push((area.approx(x, y) * 255.0).round() as u8);
        }
    }
    out
}

impl Renderer for BoxPainter {
    fn name(&self) -> &str {
        "box-painter"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        if self.fault == BoxFault::RefusesFirstThenAlternates && self.rasterized.is_empty() {
            // Counted as never rasterized.
            self.rasterized.push((fill.clone(), 0));
            return Err(Error::TooManySegments {
                count: fill.segments.len(),
            });
        }
        let mut b = Rect::default();
        if let Some(first) = fill.segments.first() {
            b = Rect::new(first.x0, first.y0, first.x0, first.y0);
            for s in &fill.segments {
                for (x, y) in [(s.x0, s.y0), (s.x1, s.y1)] {
                    b = Rect::new(b.x0.min(x), b.y0.min(y), b.x1.max(x), b.y1.max(y));
                }
            }
            b = Rect::new(
                b.x0.div_euclid(SUBPIXELS_PER_PIXEL),
                b.y0.div_euclid(SUBPIXELS_PER_PIXEL),
                -(-b.x1).div_euclid(SUBPIXELS_PER_PIXEL),
                -(-b.y1).div_euclid(SUBPIXELS_PER_PIXEL),
            );
        }
        let mut cover = None;
        match self.fault {
            BoxFault::DriftingRasters => {
                let d = (self.made % 3) as i32;
                b = Rect::new(b.x0 + d, b.y0, b.x1 + d, b.y1);
            }
            BoxFault::AlternateRasterizations | BoxFault::RefusesFirstThenAlternates => {
                let d = (self.times_before(fill) % 2) as i32;
                b = Rect::new(b.x0 + d, b.y0, b.x1 + d, b.y1);
            }
            BoxFault::OutsideBox if !b.is_empty() => {
                let grown = Rect::new(b.x0 - 1, b.y0 - 1, b.x1 + 1, b.y1 + 1);
                let mut c = exact_cover(fill, grown);
                let w = grown.x1 - grown.x0;
                for y in grown.y0..grown.y1 {
                    for x in grown.x0..grown.x1 {
                        if !b.contains(x, y) {
                            c[((y - grown.y0) * w + (x - grown.x0)) as usize] = 255;
                        }
                    }
                }
                b = grown;
                cover = Some(c);
            }
            BoxFault::ExactCover | BoxFault::NonGrey | BoxFault::OffNearEdges if !b.is_empty() => {
                let mut c = exact_cover(fill, b);
                if self.fault == BoxFault::OffNearEdges {
                    for v in &mut c {
                        if (1..255).contains(v) {
                            *v = if *v < 128 { *v + 10 } else { *v - 10 };
                        }
                    }
                }
                cover = Some(c);
            }
            _ => {}
        }
        self.made += 1;
        let id = match self.fault {
            BoxFault::ReusesIds => (1..)
                .map(RasterId)
                .find(|id| !self.boxes.contains_key(id))
                .expect("a free id"),
            BoxFault::ReusesOldestId => self.freed.pop_front().unwrap_or(RasterId(self.made)),
            _ => RasterId(self.made),
        };
        self.boxes.insert(
            id,
            BoxRaster {
                fill: fill.clone(),
                bounds: b,
                cover,
            },
        );
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.boxes
            .remove(&raster)
            .map(|_| self.freed.push_back(raster))
            .ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.boxes
            .get(&raster)
            .map(|_| RasterValue::new())
            .ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.boxes.contains_key(&id))?;
        self.renders += 1;
        if let BoxFault::CulledThenFails(n) = self.fault
            && self.renders > n
        {
            return Err(Error::UnknownRaster {
                raster: RasterId(u32::MAX),
                instance: None,
            });
        }
        if self.fault == BoxFault::RefusesDuplicates {
            for (j, b) in frame.instances.iter().enumerate() {
                let duplicate = frame.instances[..j].iter().any(|a| {
                    a.raster != b.raster && self.boxes[&a.raster].fill == self.boxes[&b.raster].fill
                });
                if duplicate {
                    return Err(Error::UnknownRaster {
                        raster: b.raster,
                        instance: Some(j),
                    });
                }
            }
        }
        let size = frame.size;
        let placed: Vec<(Rect, i32, i32, &BoxRaster, Color)> = frame
            .instances
            .iter()
            .map(|inst| {
                let raster = &self.boxes[&inst.raster];
                let b = raster.bounds;
                let (mut dx, dy) = match self.fault {
                    BoxFault::IgnoresOffsets => (0, 0),
                    _ => (inst.dx, inst.dy),
                };
                if self.fault == BoxFault::TileDependent && tile == TileSize::T4 {
                    dx += 1;
                }
                let moved = Rect::new(b.x0 + dx, b.y0 + dy, b.x1 + dx, b.y1 + dy);
                let r = spinext_testkit::scene::intersect(moved, inst.clip);
                (r, dx, dy, raster, inst.color)
            })
            .filter(|(r, ..)| {
                !self.culls()
                    || frame
                        .damage
                        .iter()
                        .any(|d| !spinext_testkit::scene::intersect(*r, *d).is_empty())
            })
            .collect();
        for y in 0..size.height {
            for x in 0..size.width {
                let (xi, yi) = (x as i32, y as i32);
                if !self.culls() && !in_written_set(&frame.damage, tile, size, xi, yi) {
                    continue;
                }
                let mut color = placed
                    .iter()
                    .rev()
                    .find(|(r, ..)| r.contains(xi, yi))
                    .map_or(frame.background, |(_, dx, dy, raster, c)| {
                        scale(*c, raster.coverage(xi - dx, yi - dy))
                    });
                if self.fault == BoxFault::NonGrey
                    && placed.iter().any(|(r, ..)| r.contains(xi, yi))
                {
                    color.g = color.g.saturating_sub(1);
                }
                target.set_pixel(x, y, color);
            }
        }
        Ok(())
    }
}

#[test]
fn check_11_sequences_passes_a_consistent_fake() {
    let mut r = BoxPainter::new(BoxFault::None);
    let report = conformance::check_sequences(prepare_box, &mut r);
    let summary = report.summary(Check::Sequences).expect("check ran");
    assert_eq!(
        summary.cases,
        conformance::SEQUENCE_SEEDS.len() * 3 * (conformance::SEQUENCE_STEPS + 1)
    );
    assert!(report.is_ok(), "{report}");
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes.keys());
}

#[test]
fn check_11_sequences_fails_on_fakes() {
    let report = conformance::check_sequences(
        prepare_box,
        &mut BoxPainter::new(BoxFault::WholeSurfaceCulled),
    );
    assert_fails(&report, Check::Sequences, &["R44"], &[]);
    let report =
        conformance::check_sequences(prepare_box, &mut BoxPainter::new(BoxFault::IgnoresOffsets));
    assert_fails(&report, Check::Sequences, &["R44"], &[]);
    let report =
        conformance::check_sequences(prepare_box, &mut BoxPainter::new(BoxFault::DriftingRasters));
    assert_fails(&report, Check::Sequences, &["R46", "P2"], &["R44"]);
}

#[test]
fn check_12_corpus_fails_on_fakes_or_is_skipped() {
    let report = conformance::check_corpus(prepare_nothing, &mut BackgroundEverywhere::default());
    let summary = report.summary(Check::Corpus).expect("check ran");
    if spinext_testkit::corpus::corpus_tests_dir().is_dir() {
        assert!(!summary.skipped);
        assert_fails(&report, Check::Corpus, &["R36"], &[]);
    } else if conformance::corpus_required() {
        // The corpus is absent and SPINEXT_REQUIRE_CORPUS is set.
        assert!(!summary.skipped);
        assert_fails(&report, Check::Corpus, &["R47"], &[]);
    } else {
        assert!(summary.skipped);
        assert_eq!((summary.cases, summary.failures), (0, 0));
        assert_eq!(report.skipped().collect::<Vec<_>>(), vec![Check::Corpus]);
        assert!(report.to_string().contains("SKIPPED"), "{report}");
    }
}

#[test]
fn check_9_passes_box_painter_none() {
    let mut r = BoxPainter::new(BoxFault::None);
    let report = conformance::check_damage(&mut r);
    assert!(report.summary(Check::Damage).unwrap().cases > 0);
    assert!(report.is_ok(), "{report}");
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes.keys());
}

#[test]
fn check_10_seeded_passes_box_painter_none() {
    let mut r = BoxPainter::new(BoxFault::None);
    let report = conformance::check_reuse_seeded(&mut r);
    assert!(report.summary(Check::Reuse).unwrap().cases > 0);
    assert!(report.is_ok(), "{report}");
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes.keys());
}

#[test]
fn check_9_fails_on_output_that_depends_on_the_tile_size() {
    let report = conformance::check_damage(&mut BoxPainter::new(BoxFault::TileDependent));
    assert_fails(&report, Check::Damage, &["R45"], &["R44"]);
}

#[test]
fn check_10_seeded_fails_on_rasters_that_differ_when_made_again() {
    let report =
        conformance::check_reuse_seeded(&mut BoxPainter::new(BoxFault::AlternateRasterizations));
    assert_fails(&report, Check::Reuse, &["R46"], &[]);
    for part in ["rebuilt versus retained", "repeated run"] {
        assert!(
            report
                .failures_of(Check::Reuse)
                .any(|f| f.case.ends_with(part)),
            "no failure of {part}\n{report}"
        );
    }
}

#[test]
fn check_10_reuse_runs_its_seeded_part() {
    // Only the seeded part has a "repeated run" case.
    let mut r = BoxPainter::new(BoxFault::RefusesFirstThenAlternates);
    let report = conformance::check_reuse(&mut r);
    assert!(
        report
            .failures_of(Check::Reuse)
            .any(|f| f.rule == "R46" && f.case.ends_with("repeated run")),
        "no failure of the repeated run\n{report}"
    );
}

#[test]
fn check_10_fails_on_a_renderer_that_refuses_duplicate_rasters() {
    // The fake fails every fixture comparison anyway; what shows that the
    // check uses duplicates is the render error in the retained-raster
    // cases, which name each fixture's rasters at most once otherwise.
    let report = conformance::check_reuse(&mut BoxPainter::new(BoxFault::RefusesDuplicates));
    assert_fails(&report, Check::Reuse, &["R46"], &["P2"]);
    assert!(
        report.failures_of(Check::Reuse).any(|f| f.rule == "R46"
            && f.case.starts_with("retained raster")
            && f.actual.starts_with("error")),
        "no render error in a retained-raster case\n{report}"
    );
}

#[test]
fn check_5_passes_exact_cover() {
    let mut r = BoxPainter::new(BoxFault::ExactCover);
    let report = conformance::check_p3_r35_coverage(&mut r);
    assert!(report.summary(Check::P3R35Coverage).unwrap().cases > 0);
    assert!(report.is_ok(), "{report}");
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes.keys());
}

#[test]
fn check_7_passes_exact_cover() {
    let mut r = BoxPainter::new(BoxFault::ExactCover);
    let report = conformance::check_r36_accuracy(prepare_from_fixtures, &mut r);
    assert!(report.summary(Check::R36Accuracy).unwrap().cases > 0);
    assert!(report.is_ok(), "{report}");
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes.keys());
}

#[test]
fn check_5_fails_on_unequal_channels() {
    let report = conformance::check_p3_r35_coverage(&mut BoxPainter::new(BoxFault::NonGrey));
    assert_fails(&report, Check::P3R35Coverage, &["R38"], &[]);
}

#[test]
fn check_5_fails_on_coverage_outside_the_box() {
    let report = conformance::check_p3_r35_coverage(&mut BoxPainter::new(BoxFault::OutsideBox));
    // A pixel outside the bounding box meets no segment and has winding
    // number 0, so coverage there also breaks R35.
    assert_fails(&report, Check::P3R35Coverage, &["P3", "R35"], &[]);
}

#[test]
fn check_7_fails_on_coverage_a_few_levels_off_near_edges() {
    let mut r = BoxPainter::new(BoxFault::OffNearEdges);
    let report = conformance::check_r36_accuracy(prepare_from_fixtures, &mut r);
    assert_fails(&report, Check::R36Accuracy, &["R36"], &[]);
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes.keys());
}

#[test]
fn check_11_does_not_blame_damage_when_attribution_fails() {
    // The first seed and tile size play retained with minimal damage and
    // then rebuilt with full damage; every later render fails, so the
    // attributing play for that first pair fails too.
    let first_two_plays = 2 * (conformance::SEQUENCE_STEPS + 1);
    let mut r = BoxPainter::new(BoxFault::CulledThenFails(first_two_plays));
    let report = conformance::check_sequences(prepare_box, &mut r);
    assert_fails(&report, Check::Sequences, &["R46"], &[]);
    assert!(
        report
            .failures_of(Check::Sequences)
            .any(|f| f.expected.contains("attribution play failed")),
        "{report}"
    );
}
