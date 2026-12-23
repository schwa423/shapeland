// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The staged model against the frozen goldens (check 13).
//!
//! The goldens' hashes are `cpu`'s whole-frame output, so this is the
//! byte comparison with `cpu` on the built-in golden scenes (frame
//! fixtures, worked examples, multi-app scenes) and on resvg's corpus, at
//! tile sizes 4, 8 and 16.

use spinext_core::Renderer;
use spinext_metal::model::ModelRenderer;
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

/// Runs the goldens check on `r` and requires it clean.
#[track_caller]
fn goldens_match(r: &mut dyn Renderer) {
    let report = goldens::check_goldens(spinext_core::prepare, r);
    assert_clean(&report);
}

/// The goldens check with `cpu` in the model's place, on the golden
/// scenes not taken from the corpus: every one matches, so the helper
/// runs as it stands and a failure of `goldens_match_on_model` is the
/// model's.
/// The whole check on `cpu` is `spinext-cpu/tests/goldens.rs`.
#[test]
fn builtin_goldens_pass_on_cpu() {
    let mut r = spinext_cpu::CpuRenderer::new();
    let report = goldens::check_goldens_where(spinext_core::prepare, &mut r, &|name| {
        Source::of(name) != Some(Source::Corpus)
    });
    assert!(
        report.summary(Check::Goldens).is_some_and(|s| s.cases > 0),
        "no golden compared\n{report}"
    );
    assert_conforms(&report);
}

/// Every golden scene, at tile sizes 4, 8 and 16, matches its golden on
/// the model.
#[test]
fn goldens_match_on_model() {
    goldens_match(&mut ModelRenderer::new());
}

/// Every golden scene with images, at tile sizes 4, 8 and 16, matches its
/// golden on
/// the model.
#[test]
#[ignore = "i5"]
fn image_goldens_match_on_model() {
    let report = goldens::check_goldens_images(&mut ModelRenderer::new());
    assert_conforms(&report);
    let cases = report.summary(Check::Goldens).map_or(0, |s| s.cases);
    let list = goldens::load_image_list().expect("goldens-images.txt");
    assert_eq!(cases, list.len(), "every golden compared\n{report}");
}
