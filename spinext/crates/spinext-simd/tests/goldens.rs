// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd` against the frozen goldens, at 1 thread and at 4.
//!
//! The goldens' hashes are `cpu`'s whole-frame output, so this is the
//! byte comparison with `cpu` on the built-in golden scenes (frame
//! fixtures, worked examples, multi-app scenes) and on resvg's corpus, at
//! tile sizes 4, 8 and 16.

use spinext_simd::SimdRenderer;
use spinext_testkit::conformance::{Check, Report, assert_conforms, corpus_required};
use spinext_testkit::goldens::{self, Source};

/// Requires the goldens check to have run cases with no failures, and to
/// have compared every golden when the corpus is present or required, or
/// else every golden not taken from the corpus.
#[track_caller]
fn assert_clean(report: &Report) {
    let summary = report
        .summary(Check::Goldens)
        .unwrap_or_else(|| panic!("the goldens check did not report\n{report}"));
    assert!(
        summary.cases > 0,
        "the goldens check ran no cases\n{report}"
    );
    assert_conforms(report);
    let list = goldens::load_list().expect("goldens.txt");
    let builtin = list
        .iter()
        .filter(|g| Source::of(&g.name) != Some(Source::Corpus))
        .count();
    let corpus_present =
        goldens::corpus_entries().is_ok() && spinext_testkit::corpus::corpus_tests_dir().is_dir();
    if corpus_present || corpus_required() {
        assert_eq!(summary.cases, list.len(), "every golden compared\n{report}");
    } else {
        assert_eq!(
            summary.cases, builtin,
            "every non-corpus golden compared\n{report}"
        );
    }
}

/// Every golden scene, at tile sizes 4, 8 and 16, matches its golden with
/// 1 worker thread.
#[test]
fn goldens_match_at_1_thread() {
    let mut r = SimdRenderer::with_threads(1);
    let report = goldens::check_goldens(spinext_core::prepare, &mut r);
    assert_clean(&report);
}

/// Every golden scene, at tile sizes 4, 8 and 16, matches its golden with
/// 4 worker threads.
#[test]
fn goldens_match_at_4_threads() {
    let mut r = SimdRenderer::with_threads(4);
    let report = goldens::check_goldens(spinext_core::prepare, &mut r);
    assert_clean(&report);
}

/// Every golden scene with images, at tile sizes 4, 8 and 16, matches its
/// golden with 1
/// worker thread.
#[test]
#[ignore = "i5"]
fn image_goldens_match_at_1_thread() {
    let report = goldens::check_goldens_images(&mut SimdRenderer::with_threads(1));
    assert_conforms(&report);
    let cases = report.summary(Check::Goldens).map_or(0, |s| s.cases);
    let list = goldens::load_image_list().expect("goldens-images.txt");
    assert_eq!(cases, list.len(), "every golden compared\n{report}");
}

/// Every golden scene with images, at tile sizes 4, 8 and 16, matches its
/// golden with 4
/// worker threads.
#[test]
#[ignore = "i5"]
fn image_goldens_match_at_4_threads() {
    let report = goldens::check_goldens_images(&mut SimdRenderer::with_threads(4));
    assert_conforms(&report);
    let cases = report.summary(Check::Goldens).map_or(0, |s| s.cases);
    let list = goldens::load_image_list().expect("goldens-images.txt");
    assert_eq!(cases, list.len(), "every golden compared\n{report}");
}
