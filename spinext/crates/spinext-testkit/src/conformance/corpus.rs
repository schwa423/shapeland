// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 12: resvg's corpus against resvg's own rendering.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use spinext_core::{RasterId, Renderer, Target, TileSize};

use super::{Check, PrepareFn, Recorder, Report, release, render};
use crate::compare::{Exceptions, Outcome, TolerantComparison, compare_tolerant, dump_on_failure};
use crate::corpus::{self, CorpusScene, PremulImage};
use crate::scene::{self, FillId};

/// Check 12 (R36 against a reference renderer). For every entry of
/// `corpus-manifest.txt`: load the SVG, convert it
/// ([`scene::from_corpus`]), prepare and rasterize every fill, render the
/// whole frame onto a (0, 0, 0, 0) target, and compare with
/// [`corpus::render_reference`] using [`compare_tolerant`]. A failed
/// comparison of a path listed in `corpus-exceptions.txt` is excepted,
/// not failed, and a passing comparison of a listed path is an R36
/// failure, since its exception is no longer needed ([`judge`]);
/// exceptions cover comparisons only. Preparation,
/// rasterization and render errors are R7 failures whether or not the
/// path is listed (the input is valid: the test kit's corpus test
/// `manifest_entries_are_within_r7` checks that every manifest entry,
/// converted, is within R7's limits). Comparisons and corpus files that
/// cannot be read are R36 failures.
///
/// When the corpus has not been fetched the check prints a `SKIPPED:`
/// line and reports itself skipped, with no cases; if
/// [`REQUIRE_CORPUS_VAR`](super::REQUIRE_CORPUS_VAR) is set it instead
/// reports one R47 failure.
pub fn check_corpus(prepare: PrepareFn, r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Corpus);
    let dir = corpus::corpus_tests_dir();
    if !dir.is_dir() {
        corpus_absent(&mut rec, &dir, super::corpus_required());
        return rec.finish();
    }
    let manifest = match std::fs::read_to_string(corpus::manifest_path()) {
        Ok(text) => text,
        Err(e) => {
            rec.fail("R36", "corpus-manifest.txt", "readable", e);
            return rec.finish();
        }
    };
    let exceptions = match Exceptions::load() {
        Ok(ex) => ex,
        Err(e) => {
            rec.fail("R36", "corpus-exceptions.txt", "readable", e);
            return rec.finish();
        }
    };
    for rel in corpus::manifest_entries(&manifest) {
        rec.case();
        let path = dir.join(rel);
        let loaded = corpus::load_svg(&path)
            .and_then(|scene| corpus::render_reference(&path).map(|reference| (scene, reference)));
        match loaded {
            Ok((scene, reference)) => {
                check_entry(&mut rec, prepare, r, rel, &scene, &reference, &exceptions);
            }
            Err(e) => rec.fail("R36", rel, "the SVG loads and renders with resvg", e),
        }
    }
    rec.finish()
}

/// Records that the corpus is absent: a skip, or an R47 failure when the
/// corpus is `required`.
fn corpus_absent(rec: &mut Recorder, dir: &Path, required: bool) {
    if required {
        rec.case();
        rec.fail(
            "R47",
            "resvg corpus",
            format!(
                "the corpus at {} ({} is set)",
                dir.display(),
                super::REQUIRE_CORPUS_VAR
            ),
            "absent; run spinext/scripts/fetch-corpus.sh to fetch it",
        );
        return;
    }
    // Written to the stderr handle directly, not with eprintln!, so a
    // test harness does not capture it and the skip is always visible.
    let _ = writeln!(
        std::io::stderr(),
        "SKIPPED: conformance check 12 (corpus): resvg corpus absent; \
         run spinext/scripts/fetch-corpus.sh to fetch it"
    );
    rec.skip();
}

/// Check 12 on one loaded manifest entry `rel`: prepares, rasterizes and
/// renders `scene`, and compares the result with `reference`.
fn check_entry(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    rel: &str,
    scene: &CorpusScene,
    reference: &PremulImage,
    exceptions: &Exceptions,
) {
    let desc = scene::from_corpus(scene);

    let mut rasters: BTreeMap<FillId, RasterId> = BTreeMap::new();
    let mut made = true;
    for (&id, fill) in &desc.fills {
        let raster = match prepare(fill) {
            Ok(prepared) => r.rasterize(&prepared),
            Err(e) => Err(e),
        };
        match raster {
            Ok(raster) => {
                rasters.insert(id, raster);
            }
            Err(e) => {
                rec.fail("R7", format!("{rel}, {id}"), "a raster", e);
                made = false;
                break;
            }
        }
    }
    if made {
        let mut target = Target::new(desc.frame.size);
        match desc.to_frame(&rasters) {
            Ok(frame) => {
                if render(rec, r, "R7", rel, &frame, TileSize::T8, &mut target) {
                    let cmp = compare_tolerant(&target, reference);
                    if judge(rec, rel, &cmp, exceptions) == Outcome::Failed {
                        let _ = dump_on_failure(rel, &target, reference);
                    }
                }
            }
            // Unreachable: `from_corpus()` names only fills it holds and
            // `made` means every one was rasterized. Kept so that the
            // check records a failure rather than panicking if that
            // changes.
            Err(id) => rec.fail("R36", rel, "every fill converted", format!("{id} missing")),
        }
    }
    for (_, raster) in rasters {
        release(rec, r, "R7", rel, raster);
    }
}

/// Records the result of comparing manifest entry `rel` with resvg: an
/// R36 failure when the comparison fails and `rel` is not excepted, or
/// when it passes and `rel` is excepted (the exception is no longer
/// needed). Returns the outcome.
fn judge(
    rec: &mut Recorder,
    rel: &str,
    cmp: &TolerantComparison,
    exceptions: &Exceptions,
) -> Outcome {
    let outcome = exceptions.outcome(rel, cmp.passes());
    match &outcome {
        Outcome::Passed | Outcome::Excepted(_) => {}
        Outcome::Failed => rec.fail("R36", rel, "within tolerance of resvg", cmp),
        Outcome::UnexpectedPass => rec.fail(
            "R36",
            rel,
            "a failed comparison, since corpus-exceptions.txt lists this path",
            format_args!("passed ({cmp}); the exception is no longer needed"),
        ),
    }
    outcome
}

#[cfg(test)]
mod tests {
    use spinext_core::{Error, Fill, Frame, PreparedFill, RasterValue};

    use super::*;

    /// A renderer the tests below must never reach.
    struct Unreachable;

    impl Renderer for Unreachable {
        fn name(&self) -> &str {
            "unreachable"
        }
        fn rasterize(&mut self, _: &PreparedFill) -> Result<RasterId, Error> {
            unreachable!("rasterize")
        }
        fn release(&mut self, _: RasterId) -> Result<(), Error> {
            unreachable!("release")
        }
        fn raster_value(&mut self, _: RasterId) -> Result<RasterValue, Error> {
            unreachable!("raster_value")
        }
        fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
            unreachable!("render")
        }
    }

    fn prepare_fails(_: &Fill) -> Result<PreparedFill, Error> {
        Err(Error::NonFiniteTransform)
    }

    #[test]
    fn corpus_required_fails_without_corpus() {
        let dir = Path::new("/nonexistent/resvg/tests");
        let mut rec = Recorder::new(Check::Corpus);
        corpus_absent(&mut rec, dir, true);
        let report = rec.finish();
        let summary = report.summary(Check::Corpus).expect("check ran");
        assert!(!summary.skipped);
        assert_eq!((summary.cases, summary.failures), (1, 1));
        assert_eq!(report.failures[0].rule, "R47");
        assert!(!report.is_ok());

        let mut rec = Recorder::new(Check::Corpus);
        corpus_absent(&mut rec, dir, false);
        let report = rec.finish();
        assert_eq!(report.skipped().collect::<Vec<_>>(), vec![Check::Corpus]);
        assert!(report.is_ok());
    }

    /// A comparison of 1000 pixels with `bad` bad ones.
    fn comparison(bad: u64) -> TolerantComparison {
        TolerantComparison {
            size_mismatch: None,
            pixels: 1000,
            bad_interior: 0,
            bad_edge: bad,
            max_difference: 0,
            max_at: None,
        }
    }

    #[test]
    fn judge_reports_failures_and_stale_exceptions() {
        let exceptions = Exceptions::parse("listed.svg excepted for this test").expect("parses");
        let (pass, fail) = (comparison(0), comparison(1000));
        assert!(pass.passes() && !fail.passes());
        let cases = [
            ("other.svg", &pass, Outcome::Passed, None),
            (
                "other.svg",
                &fail,
                Outcome::Failed,
                Some("within tolerance"),
            ),
            (
                "listed.svg",
                &fail,
                Outcome::Excepted("excepted for this test".to_owned()),
                None,
            ),
            (
                "listed.svg",
                &pass,
                Outcome::UnexpectedPass,
                Some("no longer needed"),
            ),
        ];
        for (rel, cmp, outcome, failure) in cases {
            let mut rec = Recorder::new(Check::Corpus);
            rec.case();
            assert_eq!(judge(&mut rec, rel, cmp, &exceptions), outcome, "{rel}");
            let report = rec.finish();
            match failure {
                None => assert!(report.failures.is_empty(), "{rel}: {report}"),
                Some(text) => {
                    assert_eq!(report.failures.len(), 1, "{rel}: {report}");
                    assert_eq!(report.failures[0].rule, "R36");
                    assert_eq!(report.failures[0].case, rel);
                    let f = &report.failures[0];
                    assert!(
                        f.expected.contains(text) || f.actual.contains(text),
                        "{rel}: {report}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_exception_does_not_hide_a_preparation_error() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">
            <rect width="2" height="2" fill="red"/></svg>"#;
        let scene = corpus::load_svg_str(svg, None).expect("loads");
        let reference = corpus::render_reference_str(svg, None).expect("renders");
        let exceptions = Exceptions::parse("listed.svg excepted for this test").expect("parses");
        assert!(exceptions.reason("listed.svg").is_some());
        let mut rec = Recorder::new(Check::Corpus);
        check_entry(
            &mut rec,
            prepare_fails,
            &mut Unreachable,
            "listed.svg",
            &scene,
            &reference,
            &exceptions,
        );
        let report = rec.finish();
        let rules: Vec<_> = report.failures.iter().map(|f| f.rule).collect();
        assert_eq!(rules, vec!["R7"], "{report}");
        assert!(
            report.failures[0].case.starts_with("listed.svg"),
            "{report}"
        );
    }
}
