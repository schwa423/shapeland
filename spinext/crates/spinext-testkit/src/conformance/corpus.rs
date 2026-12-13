// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 12: resvg's corpus against resvg's own rendering.

use std::collections::{BTreeMap, BTreeSet};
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
/// failure, since its exception is no longer needed ([`judge`]), as is
/// a listed path that is not a manifest entry ([`unlisted_exceptions`]);
/// exceptions cover comparisons only. Preparation,
/// rasterization and render errors are R7 failures whether or not the
/// path is listed, since the input is taken to be valid. The test kit's
/// corpus test `manifest_entries_are_within_r7` checks the limits that
/// can be checked before preparation: every manifest entry, converted, is
/// within R7's surface, group, depth and instance limits, and every
/// control point, transformed, is within range. The preparation limits
/// (R21's segment count and the prepared-vertex range) are checked once
/// S1's shared preparation exists. Comparisons and corpus files that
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
        corpus_absent(
            &mut rec,
            CHECK_12_LABEL,
            &dir,
            super::corpus_required(),
            true,
        );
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
    let entries = corpus::manifest_entries(&manifest);
    check_entries(&mut rec, prepare, r, &dir, &entries, &exceptions);
    rec.finish()
}

/// Check 12 on the manifest `entries`, read from the corpus directory
/// `dir`: one case per entry ([`check_entry`]), then an R36 failure for
/// every exception that is not an entry ([`unlisted_exceptions`]).
fn check_entries(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    dir: &Path,
    entries: &[&str],
    exceptions: &Exceptions,
) {
    for &rel in entries {
        rec.case();
        let path = dir.join(rel);
        let loaded = corpus::load_svg(&path)
            .and_then(|scene| corpus::render_reference(&path).map(|reference| (scene, reference)));
        match loaded {
            Ok((scene, reference)) => {
                check_entry(rec, prepare, r, rel, &scene, &reference, exceptions, true);
            }
            Err(e) => rec.fail("R36", rel, "the SVG loads and renders with resvg", e),
        }
    }
    unlisted_exceptions(rec, entries, exceptions);
}

/// Records an R36 failure for every path in `exceptions` that is not
/// among the manifest `entries`: such an exception excepts nothing.
fn unlisted_exceptions(rec: &mut Recorder, entries: &[&str], exceptions: &Exceptions) {
    let manifest: BTreeSet<&str> = entries.iter().copied().collect();
    for path in exceptions.paths() {
        if !manifest.contains(path) {
            rec.fail(
                "R36",
                path,
                "a manifest entry, since corpus-exceptions.txt lists this path",
                "not in corpus-manifest.txt; the exception excepts nothing",
            );
        }
    }
}

/// The label check 12 gives its `SKIPPED:` line.
const CHECK_12_LABEL: &str = "conformance check 12 (corpus)";

/// Records that the corpus at `dir` is absent. When the corpus is
/// `required`, one R47 failure. Otherwise prints a `SKIPPED:` line naming
/// `label` and, if `record_skip`, marks the check skipped; a check that
/// covers more than the corpus leaves `record_skip` unset and reports on
/// the rest.
pub(crate) fn corpus_absent(
    rec: &mut Recorder,
    label: &str,
    dir: &Path,
    required: bool,
    record_skip: bool,
) {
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
            format!("absent; {}", corpus::FETCH_HINT),
        );
        return;
    }
    // Written to the stderr handle directly, not with `eprintln!()`, so a
    // test harness does not capture it and the skip is always visible.
    let _ = writeln!(
        std::io::stderr(),
        "SKIPPED: {label}: resvg corpus absent; {}",
        corpus::FETCH_HINT
    );
    if record_skip {
        rec.skip();
    }
}

/// Check 12 on one loaded manifest entry `rel`: prepares, rasterizes and
/// renders `scene`, and compares the result with `reference`. When `dump`
/// is set, a failed comparison writes its images with
/// [`dump_on_failure`].
#[allow(clippy::too_many_arguments)]
fn check_entry(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    rel: &str,
    scene: &CorpusScene,
    reference: &PremulImage,
    exceptions: &Exceptions,
    dump: bool,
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
                    if judge(rec, rel, &cmp, exceptions) == Outcome::Failed && dump {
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

    fn prepare_empty(fill: &Fill) -> Result<PreparedFill, Error> {
        Ok(PreparedFill {
            segments: Vec::new(),
            rule: fill.rule,
        })
    }

    /// Records the rasters it makes and releases. Its rasters cover
    /// nothing: a render writes the background everywhere.
    #[derive(Default)]
    struct Recording {
        rasterize_calls: usize,
        made: Vec<RasterId>,
        released: Vec<RasterId>,
        /// Fail the rasterize call with this index.
        fail_rasterize: Option<usize>,
        fail_render: bool,
    }

    impl Renderer for Recording {
        fn name(&self) -> &str {
            "recording"
        }
        fn rasterize(&mut self, _: &PreparedFill) -> Result<RasterId, Error> {
            let n = self.rasterize_calls;
            self.rasterize_calls += 1;
            if self.fail_rasterize == Some(n) {
                return Err(Error::TooManySegments { count: 0 });
            }
            let id = RasterId(n as u32);
            self.made.push(id);
            Ok(id)
        }
        fn release(&mut self, raster: RasterId) -> Result<(), Error> {
            self.released.push(raster);
            Ok(())
        }
        fn raster_value(&mut self, _: RasterId) -> Result<RasterValue, Error> {
            unreachable!("raster_value")
        }
        fn render(&mut self, frame: &Frame, _: TileSize, target: &mut Target) -> Result<(), Error> {
            if self.fail_render {
                return Err(Error::TargetSizeMismatch {
                    target: target.size(),
                    frame: frame.size,
                });
            }
            for y in 0..frame.size.height {
                for x in 0..frame.size.width {
                    target.set_pixel(x, y, frame.background);
                }
            }
            Ok(())
        }
    }

    /// Two red rectangles, as fills that are not the background.
    const TWO_RECTS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">
        <rect width="2" height="2" fill="red"/>
        <rect x="2" y="2" width="2" height="2" fill="red"/></svg>"#;

    /// Three red rectangles, as fills that are not the background.
    const THREE_RECTS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="6">
        <rect width="2" height="2" fill="red"/>
        <rect x="2" y="2" width="2" height="2" fill="red"/>
        <rect x="4" y="4" width="2" height="2" fill="red"/></svg>"#;

    /// Runs `check_entry()` on `svg`, not excepted, and returns the rules
    /// of its failures.
    fn check_rects(r: &mut Recording, svg: &str) -> Vec<&'static str> {
        let scene = corpus::load_svg_str(svg, None).expect("loads");
        let reference = corpus::render_reference_str(svg, None).expect("renders");
        let exceptions = Exceptions::parse("").expect("parses");
        let mut rec = Recorder::new(Check::Corpus);
        rec.case();
        check_entry(
            &mut rec,
            prepare_empty,
            r,
            "rects.svg",
            &scene,
            &reference,
            &exceptions,
            false,
        );
        let report = rec.finish();
        report.failures.iter().map(|f| f.rule).collect()
    }

    #[test]
    fn check_entry_releases_its_rasters_when_the_render_fails() {
        let mut r = Recording {
            fail_render: true,
            ..Recording::default()
        };
        assert_eq!(check_rects(&mut r, TWO_RECTS), vec!["R7"]);
        assert_eq!(r.made.len(), 2);
        assert_eq!(r.released, r.made);
    }

    #[test]
    fn check_entry_releases_its_rasters_when_a_rasterization_fails() {
        // The second of three rasterizations fails: the first raster is
        // made and released, and the third is never attempted.
        let mut r = Recording {
            fail_rasterize: Some(1),
            ..Recording::default()
        };
        assert_eq!(check_rects(&mut r, THREE_RECTS), vec!["R7"]);
        assert_eq!(r.rasterize_calls, 2);
        assert_eq!(r.made.len(), 1);
        assert_eq!(r.released, r.made);
    }

    #[test]
    fn check_entry_compares_the_render_with_the_reference() {
        let mut r = Recording::default();
        assert_eq!(check_rects(&mut r, TWO_RECTS), vec!["R36"]);
        assert_eq!(r.made.len(), 2);
        assert_eq!(r.released, r.made);
    }

    #[test]
    fn corpus_required_fails_without_corpus() {
        let dir = Path::new("/nonexistent/resvg/tests");
        let mut rec = Recorder::new(Check::Corpus);
        corpus_absent(&mut rec, CHECK_12_LABEL, dir, true, true);
        let report = rec.finish();
        let summary = report.summary(Check::Corpus).expect("check ran");
        assert!(!summary.skipped);
        assert_eq!((summary.cases, summary.failures), (1, 1));
        assert_eq!(report.failures[0].rule, "R47");
        assert!(!report.is_ok());

        let mut rec = Recorder::new(Check::Corpus);
        corpus_absent(&mut rec, CHECK_12_LABEL, dir, false, true);
        let report = rec.finish();
        assert_eq!(report.skipped().collect::<Vec<_>>(), vec![Check::Corpus]);
        assert!(report.is_ok());

        // Without `record_skip` the check is neither skipped nor failed.
        let mut rec = Recorder::new(Check::Goldens);
        corpus_absent(&mut rec, "corpus goldens", dir, false, false);
        let report = rec.finish();
        let summary = report.summary(Check::Goldens).expect("check ran");
        assert!(!summary.skipped);
        assert_eq!((summary.cases, summary.failures), (0, 0));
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
            let name = format!("{rel} passes={}", cmp.passes());
            let mut rec = Recorder::new(Check::Corpus);
            rec.case();
            assert_eq!(judge(&mut rec, rel, cmp, &exceptions), outcome, "{name}");
            let report = rec.finish();
            match failure {
                None => assert!(report.failures.is_empty(), "{name}: {report}"),
                Some(text) => {
                    assert_eq!(report.failures.len(), 1, "{name}: {report}");
                    assert_eq!(report.failures[0].rule, "R36", "{name}");
                    assert_eq!(report.failures[0].case, rel, "{name}");
                    let f = &report.failures[0];
                    assert!(
                        f.expected.contains(text) || f.actual.contains(text),
                        "{name}: {report}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_exception_not_in_the_manifest_is_a_failure() {
        let exceptions = Exceptions::parse("gone.svg reason\nkept.svg reason").expect("parses");
        let mut rec = Recorder::new(Check::Corpus);
        rec.case();
        unlisted_exceptions(&mut rec, &["kept.svg", "other.svg"], &exceptions);
        let report = rec.finish();
        assert_eq!(report.failures.len(), 1, "{report}");
        assert_eq!(report.failures[0].rule, "R36");
        assert_eq!(report.failures[0].case, "gone.svg");
        assert!(report.failures[0].expected.contains("a manifest entry"));
    }

    #[test]
    fn check_entries_runs_one_case_per_entry() {
        let exceptions = Exceptions::parse("listed.svg reason\ngone.svg reason").expect("parses");
        let mut rec = Recorder::new(Check::Corpus);
        check_entries(
            &mut rec,
            prepare_fails,
            &mut Unreachable,
            Path::new("/nonexistent"),
            &["listed.svg"],
            &exceptions,
        );
        let report = rec.finish();
        assert_eq!(report.failures.len(), 2, "{report}");
        // The exception does not hide the load failure.
        assert_eq!(report.failures[0].rule, "R36", "{report}");
        assert_eq!(report.failures[0].case, "listed.svg", "{report}");
        assert_eq!(
            report.failures[0].expected, "the SVG loads and renders with resvg",
            "{report}"
        );
        assert_eq!(report.failures[1].rule, "R36", "{report}");
        assert_eq!(report.failures[1].case, "gone.svg", "{report}");
        assert_eq!(report.summaries[0].cases, 1, "{report}");
    }

    /// The committed exceptions are all manifest entries. While
    /// `corpus-exceptions.txt` is empty this checks nothing; it is live
    /// from the first exception. The rule itself is tested on a
    /// non-empty list by `an_exception_not_in_the_manifest_is_a_failure`.
    #[test]
    fn committed_exceptions_are_manifest_entries() {
        let manifest = std::fs::read_to_string(corpus::manifest_path()).expect("manifest reads");
        let entries = corpus::manifest_entries(&manifest);
        let exceptions = Exceptions::load().expect("exceptions load");
        let mut rec = Recorder::new(Check::Corpus);
        rec.case();
        unlisted_exceptions(&mut rec, &entries, &exceptions);
        let report = rec.finish();
        assert!(report.failures.is_empty(), "{report}");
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
            false,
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
