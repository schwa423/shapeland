// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The conformance suite must be able to fail: every check reports
//! failures, naming the right rules, against deliberately wrong fakes.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Color, Error, Fill, Frame, PreparedFill, RasterId, RasterValue, Rect, Renderer, Segment,
    Target, TileSize, in_written_set, validate_prepared_fill, validate_render,
};
use spinext_testkit::conformance::{self, Check, Report};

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
            .map(|s| (s.x0.div_euclid(32), s.y0.div_euclid(32), 1, 0))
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
    let s = |v: f64| (v * 32.0).round() as i32;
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
    boxes: BTreeMap<RasterId, Rect>,
}

impl BoxPainter {
    fn new(fault: BoxFault) -> Self {
        Self {
            fault,
            made: 0,
            boxes: BTreeMap::new(),
        }
    }
}

impl Renderer for BoxPainter {
    fn name(&self) -> &str {
        "box-painter"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        let mut b = Rect::default();
        if let Some(first) = fill.segments.first() {
            b = Rect::new(first.x0, first.y0, first.x0, first.y0);
            for s in &fill.segments {
                for (x, y) in [(s.x0, s.y0), (s.x1, s.y1)] {
                    b = Rect::new(b.x0.min(x), b.y0.min(y), b.x1.max(x), b.y1.max(y));
                }
            }
            b = Rect::new(
                b.x0.div_euclid(32),
                b.y0.div_euclid(32),
                -(-b.x1).div_euclid(32),
                -(-b.y1).div_euclid(32),
            );
        }
        if self.fault == BoxFault::DriftingRasters {
            let d = (self.made % 3) as i32;
            b = Rect::new(b.x0 + d, b.y0, b.x1 + d, b.y1);
        }
        self.made += 1;
        let id = RasterId(self.made);
        self.boxes.insert(id, b);
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.boxes
            .remove(&raster)
            .map(|_| ())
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
        let size = frame.size;
        let placed: Vec<(Rect, Color)> = frame
            .instances
            .iter()
            .map(|inst| {
                let b = self.boxes[&inst.raster];
                let (dx, dy) = match self.fault {
                    BoxFault::IgnoresOffsets => (0, 0),
                    _ => (inst.dx, inst.dy),
                };
                let moved = Rect::new(b.x0 + dx, b.y0 + dy, b.x1 + dx, b.y1 + dy);
                let r = spinext_testkit::scene::intersect(moved, inst.clip);
                (r, inst.color)
            })
            .filter(|(r, _)| match self.fault {
                BoxFault::WholeSurfaceCulled => frame
                    .damage
                    .iter()
                    .any(|d| !spinext_testkit::scene::intersect(*r, *d).is_empty()),
                _ => true,
            })
            .collect();
        for y in 0..size.height {
            for x in 0..size.width {
                let (xi, yi) = (x as i32, y as i32);
                if self.fault != BoxFault::WholeSurfaceCulled
                    && !in_written_set(&frame.damage, tile, size, xi, yi)
                {
                    continue;
                }
                let color = placed
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(xi, yi))
                    .map_or(frame.background, |(_, c)| *c);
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
    assert!(r.boxes.is_empty(), "still held: {:?}", r.boxes);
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
    } else {
        assert!(summary.skipped);
        assert_eq!((summary.cases, summary.failures), (0, 0));
        assert_eq!(report.skipped().collect::<Vec<_>>(), vec![Check::Corpus]);
        assert!(report.to_string().contains("SKIPPED"), "{report}");
    }
}
