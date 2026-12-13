// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu` against the conformance suite (R47).
//!
//! Each test calls the test kit's per-check functions and requires every
//! check it covers to have run cases, found no failures and not been
//! skipped. The one exception is check 12, which may skip when resvg's
//! corpus is absent unless `SPINEXT_REQUIRE_CORPUS` is set; its
//! `SKIPPED:` line is then printed by the test kit. Every failure message
//! prints the report, which names the rule and the case.

use spinext_cpu::CpuRenderer;
use spinext_testkit::conformance::{self, Check, Report};

/// What to do when check 12 is skipped for want of the corpus.
const FETCH_CORPUS: &str = "check 12 is skipped when resvg's corpus is absent; \
                            run spinext/scripts/fetch-corpus.sh to fetch it";

/// Whether `check` may have been skipped: only check 12, and only when
/// the corpus is not required.
fn may_skip(check: Check) -> bool {
    check == Check::Corpus && !conformance::corpus_required()
}

/// Requires that every check in `checks` ran with cases, found no
/// failures and was not skipped, and that the report as a whole has no
/// failures and no skipped check. A check that [`may_skip`] may instead
/// have been skipped.
#[track_caller]
fn assert_clean(report: &Report, checks: &[Check]) {
    for &check in checks {
        let n = check.number();
        let title = check.title();
        let summary = report
            .summary(check)
            .unwrap_or_else(|| panic!("check {n} ({title}) did not report\n{report}"));
        if summary.skipped && may_skip(check) {
            continue;
        }
        if summary.skipped {
            let hint = if check == Check::Corpus {
                FETCH_CORPUS
            } else {
                "it must run"
            };
            panic!("check {n} ({title}) was skipped: {hint}\n{report}");
        }
        assert!(
            summary.cases > 0,
            "check {n} ({title}) ran no cases\n{report}"
        );
        assert_eq!(
            summary.failures, 0,
            "check {n} ({title}) found failures\n{report}"
        );
    }
    assert!(report.is_ok(), "conformance failures\n{report}");
    let skipped: Vec<Check> = report.skipped().filter(|&c| !may_skip(c)).collect();
    assert!(
        skipped.is_empty(),
        "checks {skipped:?} skipped: {FETCH_CORPUS}\n{report}"
    );
}

/// Checks 2 to 7: raster values, P1 segment order, P2 whole-pixel
/// translation, P3 and R35 coverage, P4 shared edges (section 4 and
/// R35), and the R36 accuracy bound against the exact-area oracle.
#[test]
fn checks_2_to_7_rasters_geometry_and_accuracy() {
    let mut r = CpuRenderer::new();
    let mut report = Report::default();
    report.merge(conformance::check_raster_values(&mut r));
    report.merge(conformance::check_p1_order(&mut r));
    report.merge(conformance::check_p2_translation(&mut r));
    report.merge(conformance::check_p3_r35_coverage(&mut r));
    report.merge(conformance::check_p4_shared_edges(&mut r));
    report.merge(conformance::check_r36_accuracy(
        spinext_core::prepare,
        &mut r,
    ));
    assert_clean(
        &report,
        &[
            Check::RasterValues,
            Check::P1Order,
            Check::P2Translation,
            Check::P3R35Coverage,
            Check::P4SharedEdges,
            Check::R36Accuracy,
        ],
    );
}

/// Checks 8 to 12: frames, damage and tile sizes (R43 to R45), reuse
/// (R46), seeded frame sequences, and resvg's corpus.
#[test]
fn checks_8_to_12_frames_damage_reuse_sequences_and_corpus() {
    let mut r = CpuRenderer::new();
    let mut report = Report::default();
    report.merge(conformance::check_frames(&mut r));
    report.merge(conformance::check_damage(&mut r));
    report.merge(conformance::check_reuse(&mut r));
    report.merge(conformance::check_sequences(spinext_core::prepare, &mut r));
    report.merge(conformance::check_corpus(spinext_core::prepare, &mut r));
    assert_clean(
        &report,
        &[
            Check::Frames,
            Check::Damage,
            Check::Reuse,
            Check::Sequences,
            Check::Corpus,
        ],
    );
}

/// The whole suite through `run_all()`, as every implementation runs it:
/// all twelve checks pass, and none is skipped except check 12 when the
/// corpus is absent and `SPINEXT_REQUIRE_CORPUS` is not set.
#[test]
fn whole_suite() {
    let mut r = CpuRenderer::new();
    let report = conformance::run_all(spinext_core::prepare, &mut r);
    conformance::assert_conforms(&report);
    assert_clean(&report, &Check::ALL);
}
