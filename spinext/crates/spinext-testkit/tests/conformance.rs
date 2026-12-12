// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The conformance suite must be able to fail: every check reports
//! failures, naming the right rules, against deliberately wrong fakes.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Error, Fill, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize,
    validate_prepared_fill, validate_render,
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
        assert!(s.failures > 0, "{:?}", s.check);
    }
    let text = report.to_string();
    assert!(text.contains("check 1 (preparation)"), "{text}");
    assert!(text.contains("check 10 (reuse)"), "{text}");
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
