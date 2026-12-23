// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The staged model against the conformance suite (R47), run as
//! `spinext-simd/tests/conformance.rs` runs `simd`, the corpus handled
//! the same way.
//!
//! Each check that uses the renderer (2 to 12 and 14) runs on its own,
//! and the whole suite runs through `run_all()`, as every implementation
//! runs it. Each test requires every check it covers to have run cases,
//! found no failures and not been skipped. The one exception is check
//! 12, which may skip when resvg's corpus is absent unless
//! `SPINEXT_REQUIRE_CORPUS` is set; its `SKIPPED:` line is then printed
//! by the test kit. Every failure message prints the report, which names
//! the rule and the case.

mod image_cases;
mod stage_check;

use image_cases::AsKit;
use spinext_metal::model::ModelRenderer;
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

/// The model under test.
fn renderer() -> ModelRenderer {
    ModelRenderer::new()
}

/// `assert_clean` and `run_all()` with `cpu` in the model's place: the
/// whole suite passes, so the helper and the suite run as they stand and
/// a failure of the `check_*` tests and `whole_suite`, run on the model,
/// is the model's.
#[test]
fn whole_suite_passes_on_cpu() {
    let mut r = spinext_cpu::CpuRenderer::new();
    let report = conformance::run_all(spinext_core::prepare, &mut r);
    conformance::assert_conforms(&report);
    assert_clean(&report, &Check::ALL);
}

/// Check 2: raster values (fixtures and section 9).
#[test]
fn check_02_raster_values() {
    let report = conformance::check_raster_values(&mut renderer());
    assert_clean(&report, &[Check::RasterValues]);
}

/// Check 3: P1, segment order does not matter.
#[test]
fn check_03_p1_order() {
    let report = conformance::check_p1_order(&mut renderer());
    assert_clean(&report, &[Check::P1Order]);
}

/// Check 4: P2, whole-pixel translation.
#[test]
fn check_04_p2_translation() {
    let report = conformance::check_p2_translation(&mut renderer());
    assert_clean(&report, &[Check::P2Translation]);
}

/// Check 5: P3 and R35 coverage.
#[test]
fn check_05_p3_r35_coverage() {
    let report = conformance::check_p3_r35_coverage(&mut renderer());
    assert_clean(&report, &[Check::P3R35Coverage]);
}

/// Check 6: P4, shared edges cancel.
#[test]
fn check_06_p4_shared_edges() {
    let report = conformance::check_p4_shared_edges(&mut renderer());
    assert_clean(&report, &[Check::P4SharedEdges]);
}

/// Check 7: the R36 accuracy bound against the exact-area
/// oracle.
#[test]
fn check_07_r36_accuracy() {
    let report = conformance::check_r36_accuracy(spinext_core::prepare, &mut renderer());
    assert_clean(&report, &[Check::R36Accuracy]);
}

/// Check 8: frames (fixtures, section 9 frames, deep groups,
/// errors).
#[test]
fn check_08_frames() {
    let report = conformance::check_frames(&mut renderer());
    assert_clean(&report, &[Check::Frames]);
}

/// Check 9: damage (R43 to R45).
#[test]
fn check_09_damage() {
    let report = conformance::check_damage(&mut renderer());
    assert_clean(&report, &[Check::Damage]);
}

/// Check 10: reuse (R46).
#[test]
fn check_10_reuse() {
    let report = conformance::check_reuse(&mut renderer());
    assert_clean(&report, &[Check::Reuse]);
}

/// Check 11: seeded frame sequences, incremental equals fresh.
#[test]
fn check_11_sequences() {
    let report = conformance::check_sequences(spinext_core::prepare, &mut renderer());
    assert_clean(&report, &[Check::Sequences]);
}

/// Check 12: resvg's corpus against resvg, with a tolerance.
#[test]
fn check_12_corpus() {
    let report = conformance::check_corpus(spinext_core::prepare, &mut renderer());
    assert_clean(&report, &[Check::Corpus]);
}

/// Check 14: frames with group clips (R47 item 11).
#[test]
fn check_14_clipped_frames() {
    let report = conformance::check_clipped_frames(spinext_core::prepare, &mut renderer());
    assert_clean(&report, &[Check::ClippedFrames]);
}

/// Check 15: frames with images (R47 item 12), each frame compared with
/// `cpu`'s too.
#[test]
#[ignore = "i5"]
fn check_15_images() {
    let mut cpu = spinext_cpu::CpuRenderer::new();
    let report =
        conformance::check_images_against(spinext_core::prepare, &mut renderer(), &mut cpu);
    assert_clean(&report, &[Check::Images]);
}

/// Renders into images (check 15's part for renderers that have them).
#[test]
#[ignore = "i5"]
fn check_15_renders_into_images() {
    let mut r = AsKit(renderer());
    let report = conformance::check_renders_into_images(spinext_core::prepare, &mut r);
    assert_clean(&report, &[Check::Images]);
}

/// The whole suite through `run_all()`: all conformance checks
/// (1 to 12 and 14) pass, and none is skipped except check 12
/// when the corpus is absent and `SPINEXT_REQUIRE_CORPUS` is
/// not set.
#[test]
fn whole_suite() {
    let mut r = renderer();
    let report = conformance::run_all(spinext_core::prepare, &mut r);
    conformance::assert_conforms(&report);
    assert_clean(&report, &Check::ALL);
}
