// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The conformance suite every Spinext implementation must pass (R47).
//!
//! Each check is a function taking what it needs: a preparation function
//! ([`PrepareFn`]), a renderer (`&mut dyn Renderer`), or both. It returns
//! a [`Report`]: the number of cases it ran and its failures, each naming
//! the rule it tests, the case, and expected versus actual. A check never
//! panics on a wrong answer. [`run_all`] runs the conformance checks
//! ([`Check::ALL`]: checks 1 to 12, 14 and 15), not the goldens check (13),
//! which [`crate::goldens::check_goldens`] runs; [`assert_conforms`]
//! panics with a readable summary if a report has
//! failures, for implementation crates to call from their tests:
//!
//! ```ignore
//! let report = spinext_testkit::conformance::run_all(prepare, &mut renderer);
//! spinext_testkit::conformance::assert_conforms(&report);
//! ```
//!
//! Expected values come from `SPEC.md`'s worked examples
//! ([`crate::fixtures::examples`]), the prototype's fixtures
//! ([`crate::fixtures`]), the exact-area oracle ([`crate::exact_area`]) and
//! properties the specification states. Nothing here prepares, rasterizes,
//! computes coverage or composites.
//!
//! Coverage is observed through [`Renderer::render`]: one instance of
//! colour (255, 255, 255, 255) and opacity 255 over a (0, 0, 0, 0)
//! background gives the coverage in every channel (R38, R39).
//!
//! Every check releases the rasters it makes before returning, so the
//! renderer holds nothing between checks.
//!
//! Check 12 needs resvg's corpus, fetched by
//! `spinext/scripts/fetch-corpus.sh`. Without it the check is skipped,
//! and a skipped check passes [`assert_conforms`] unless the environment
//! variable [`REQUIRE_CORPUS_VAR`] is set; see [`corpus_required`].
//!
//! [`run_all`] takes one renderer, so it does not test R47 item 10's
//! clause on identical bytes across thread counts; each multithreaded
//! implementation crate tests that clause itself (S3's gate).

mod accuracy;
mod clips;
mod corpus;
mod frames;
mod geometry;
mod images;
mod preparation;
mod rasters;
mod sequences;

use std::fmt;

use spinext_core::{
    Color, Frame, Instance, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
};

pub use accuracy::check_r36_accuracy;
pub use clips::check_clipped_frames;
pub use corpus::check_corpus;
pub(crate) use corpus::corpus_absent;
pub use frames::{check_damage, check_frames, check_reuse, check_reuse_seeded};
pub use images::{
    RendersIntoImages, check_images, check_images_against, check_renders_into_images,
};
pub use preparation::check_preparation;
pub use rasters::{
    check_p1_order, check_p2_translation, check_p3_r35_coverage, check_p4_shared_edges,
    check_raster_values,
};
pub use sequences::{SEQUENCE_SEEDS, SEQUENCE_STEPS, SEQUENCE_SURFACE, check_sequences};

pub use crate::PrepareFn;
pub use crate::rng::Rng;

/// The checks: R47's first ten, numbered as there, then the sequence
/// check (11) and the corpus check (12); the goldens check (13), run by
/// [`crate::goldens::check_goldens`] rather than [`run_all`]; and the
/// clipped-frames check (14, R47 item 11). The conformance checks, those
/// [`run_all`] runs, are 1 to 12 and 14.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Check {
    /// 1. Preparation: fixtures bit for bit, worked examples, errors.
    Preparation,
    /// 2. Raster values: fixtures and section 9.
    RasterValues,
    /// 3. P1: segment order does not matter.
    P1Order,
    /// 4. P2: whole-pixel translation.
    P2Translation,
    /// 5. P3 and R35: rows cancel, zero outside the bounding box, exact
    ///    interior and exterior.
    P3R35Coverage,
    /// 6. P4: shared edges cancel.
    P4SharedEdges,
    /// 7. R36: the accuracy bound against the exact-area oracle.
    R36Accuracy,
    /// 8. Frames: fixtures, section 9 frames, deep groups, errors.
    Frames,
    /// 9. Damage (R44, R45).
    Damage,
    /// 10. Reuse (R46).
    Reuse,
    /// 11. Seeded frame sequences: incremental equals fresh (R44, R46,
    ///     P2).
    Sequences,
    /// 12. resvg's corpus against resvg, with a tolerance.
    Corpus,
    /// 13. Goldens: whole frames byte-identical to `cpu`'s frozen output
    ///     ([`crate::goldens`]). Not in [`Check::ALL`] or [`run_all`]; run
    ///     it with [`crate::goldens::check_goldens`].
    Goldens,
    /// 14. Frames with group clips (R47 item 11): clip fixtures, damage,
    ///     P5, P6 and the clip errors.
    ClippedFrames,
    /// 15. Frames with images (R47 item 12): image fixtures, damage, P7 to
    ///     P9, images made, written and released, and R7's image errors.
    ///     [`run_all`] runs [`check_images`]; [`check_images_against`]
    ///     compares with `cpu`'s frames too, and
    ///     [`check_renders_into_images`] is for a renderer that can.
    Images,
}

impl Check {
    /// The conformance checks, 1 to 12, 14 and 15, in that order: the checks
    /// [`run_all`] runs. Not the goldens check (13); see
    /// [`crate::goldens::check_goldens`].
    pub const ALL: [Self; 14] = [
        Self::Preparation,
        Self::RasterValues,
        Self::P1Order,
        Self::P2Translation,
        Self::P3R35Coverage,
        Self::P4SharedEdges,
        Self::R36Accuracy,
        Self::Frames,
        Self::Damage,
        Self::Reuse,
        Self::Sequences,
        Self::Corpus,
        Self::ClippedFrames,
        Self::Images,
    ];

    /// The check's number: its place in R47's list, or 11 and 12, or 13
    /// for the goldens, or 14 for clipped frames, or 15 for images.
    pub fn number(self) -> usize {
        match self {
            Self::Goldens => 13,
            Self::ClippedFrames => 14,
            Self::Images => 15,
            _ => Self::ALL.iter().position(|&c| c == self).unwrap_or(0) + 1,
        }
    }

    /// A short title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Preparation => "preparation",
            Self::RasterValues => "raster values",
            Self::P1Order => "P1 segment order",
            Self::P2Translation => "P2 whole-pixel translation",
            Self::P3R35Coverage => "P3 and R35 coverage",
            Self::P4SharedEdges => "P4 shared edges",
            Self::R36Accuracy => "R36 accuracy bound",
            Self::Frames => "frames",
            Self::Damage => "damage",
            Self::Reuse => "reuse",
            Self::Sequences => "sequences",
            Self::Corpus => "corpus",
            Self::ClippedFrames => "clipped frames",
            Self::Goldens => "goldens",
            Self::Images => "images",
        }
    }
}

/// One wrong answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The check that found it.
    pub check: Check,
    /// The rule or property it violates, such as `"R24"` or `"P2"`.
    pub rule: &'static str,
    /// The case: a fixture name, an example number or a seeded case.
    pub case: String,
    /// What was expected.
    pub expected: String,
    /// What the implementation gave.
    pub actual: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] {}: expected {}, got {}",
            self.rule, self.case, self.expected, self.actual
        )
    }
}

/// What one check did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckSummary {
    /// The check.
    pub check: Check,
    /// The number of cases it ran.
    pub cases: usize,
    /// The number of failures it found, including any not kept in
    /// [`Report::failures`].
    pub failures: usize,
    /// The check could not run (check 12 without the corpus). A skipped
    /// check has no cases and no failures, and is not a pass.
    pub skipped: bool,
}

/// The result of one or more checks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// One entry per check run.
    pub summaries: Vec<CheckSummary>,
    /// The failures, at most [`KEPT_FAILURES`] per rule in each check.
    pub failures: Vec<Failure>,
}

/// The most failures a check keeps in its report for each rule; the rest
/// are counted.
pub const KEPT_FAILURES: usize = 50;

impl Report {
    /// True when no check found a failure. Skipped checks found none;
    /// see [`Report::skipped`].
    pub fn is_ok(&self) -> bool {
        self.summaries.iter().all(|s| s.failures == 0)
    }

    /// The summary of `check`, if it ran.
    pub fn summary(&self, check: Check) -> Option<&CheckSummary> {
        self.summaries.iter().find(|s| s.check == check)
    }

    /// The checks that were skipped.
    pub fn skipped(&self) -> impl Iterator<Item = Check> + '_ {
        self.summaries.iter().filter(|s| s.skipped).map(|s| s.check)
    }

    /// The kept failures of `check`.
    pub fn failures_of(&self, check: Check) -> impl Iterator<Item = &Failure> {
        self.failures.iter().filter(move |f| f.check == check)
    }

    /// Appends another report.
    pub fn merge(&mut self, other: Report) {
        self.summaries.extend(other.summaries);
        self.failures.extend(other.failures);
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const SHOWN: usize = 5;
        for s in &self.summaries {
            if s.skipped {
                writeln!(
                    f,
                    "check {} ({}): SKIPPED",
                    s.check.number(),
                    s.check.title()
                )?;
                continue;
            }
            writeln!(
                f,
                "check {} ({}): {} cases, {} failures",
                s.check.number(),
                s.check.title(),
                s.cases,
                s.failures
            )?;
            for failure in self.failures_of(s.check).take(SHOWN) {
                writeln!(f, "    {failure}")?;
            }
            if s.failures > SHOWN {
                writeln!(f, "    ... and {} more", s.failures - SHOWN)?;
            }
        }
        Ok(())
    }
}

/// Runs the conformance checks of [`Check::ALL`], 1 to 12, 14 and 15. The
/// goldens check (13) is run separately, by [`crate::goldens::check_goldens`].
pub fn run_all(prepare: PrepareFn, renderer: &mut dyn Renderer) -> Report {
    let mut report = Report::default();
    report.merge(check_preparation(prepare));
    report.merge(check_raster_values(renderer));
    report.merge(check_p1_order(renderer));
    report.merge(check_p2_translation(renderer));
    report.merge(check_p3_r35_coverage(renderer));
    report.merge(check_p4_shared_edges(renderer));
    report.merge(check_r36_accuracy(prepare, renderer));
    report.merge(check_frames(renderer));
    report.merge(check_damage(renderer));
    report.merge(check_reuse(renderer));
    report.merge(check_sequences(prepare, renderer));
    report.merge(check_corpus(prepare, renderer));
    report.merge(check_clipped_frames(prepare, renderer));
    report.merge(check_images(prepare, renderer));
    report
}

/// The environment variable that makes a missing corpus a failure:
/// `SPINEXT_REQUIRE_CORPUS`. Milestone checks set it with the corpus
/// fetched.
pub const REQUIRE_CORPUS_VAR: &str = "SPINEXT_REQUIRE_CORPUS";

/// True when [`REQUIRE_CORPUS_VAR`] is set to a non-empty value. Then
/// check 12 reports a missing corpus as a failure instead of skipping,
/// [`assert_conforms`] panics on any skipped check, and the test kit's
/// own corpus tests fail instead of skipping.
pub fn corpus_required() -> bool {
    std::env::var_os(REQUIRE_CORPUS_VAR).is_some_and(|v| !v.is_empty())
}

/// Panics with a summary of the report if it has failures.
///
/// A skipped check has no failures, so without [`REQUIRE_CORPUS_VAR`] it
/// passes here: a report whose check 12 was skipped for want of the
/// corpus does not panic. [`Report::skipped`] lists the skipped checks.
/// With the variable set (see [`corpus_required`]), a skipped check
/// panics too.
#[track_caller]
pub fn assert_conforms(report: &Report) {
    assert_conforms_with(report, corpus_required());
}

/// [`assert_conforms`], with skipped checks failing when `require_all`.
#[track_caller]
fn assert_conforms_with(report: &Report, require_all: bool) {
    let skipped: Vec<Check> = report.skipped().collect();
    if !report.is_ok() {
        let total: usize = report.summaries.iter().map(|s| s.failures).sum();
        panic!("Spinext conformance: {total} failures\n{report}");
    }
    if require_all && !skipped.is_empty() {
        panic!(
            "Spinext conformance: checks {skipped:?} skipped with {REQUIRE_CORPUS_VAR} set\n{report}"
        );
    }
}

// ------------------------------------------------------------------ helpers

/// Collects the cases and failures of one check.
pub(crate) struct Recorder {
    check: Check,
    cases: usize,
    failed: usize,
    skipped: bool,
    failures: Vec<Failure>,
}

impl Recorder {
    pub(crate) fn new(check: Check) -> Self {
        Self {
            check,
            cases: 0,
            failed: 0,
            skipped: false,
            failures: Vec::new(),
        }
    }

    /// Counts one case.
    pub(crate) fn case(&mut self) {
        self.cases += 1;
    }

    /// Marks the check skipped: it could not run.
    pub(crate) fn skip(&mut self) {
        self.skipped = true;
    }

    /// Records a failure.
    pub(crate) fn fail(
        &mut self,
        rule: &'static str,
        case: impl fmt::Display,
        expected: impl fmt::Display,
        actual: impl fmt::Display,
    ) {
        self.failed += 1;
        if self.failures.iter().filter(|f| f.rule == rule).count() < KEPT_FAILURES {
            self.failures.push(Failure {
                check: self.check,
                rule,
                case: case.to_string(),
                expected: expected.to_string(),
                actual: actual.to_string(),
            });
        }
    }

    /// Records a failure if `expected != actual`; returns whether they
    /// were equal.
    pub(crate) fn expect_eq<T: PartialEq + fmt::Debug>(
        &mut self,
        rule: &'static str,
        case: impl fmt::Display,
        expected: &T,
        actual: &T,
    ) -> bool {
        if expected == actual {
            true
        } else {
            self.fail(rule, case, format!("{expected:?}"), format!("{actual:?}"));
            false
        }
    }

    pub(crate) fn finish(self) -> Report {
        Report {
            summaries: vec![CheckSummary {
                check: self.check,
                cases: self.cases,
                failures: self.failed,
                skipped: self.skipped,
            }],
            failures: self.failures,
        }
    }
}

/// Rasterizes `fill`, recording a failure under `rule` if the renderer
/// refuses it.
pub(crate) fn rasterize(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    fill: &PreparedFill,
) -> Option<RasterId> {
    match r.rasterize(fill) {
        Ok(id) => Some(id),
        Err(e) => {
            rec.fail(rule, case, "a raster", format!("error: {e}"));
            None
        }
    }
}

/// Rasterizes `fill` and reads its raster value back, releasing the
/// raster. Records a failure under `rule` on any error.
pub(crate) fn raster_value_of(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    fill: &PreparedFill,
) -> Option<spinext_core::RasterValue> {
    let id = rasterize(rec, r, rule, case, fill)?;
    let value = r.raster_value(id);
    release(rec, r, rule, case, id);
    match value {
        Ok(v) => Some(v),
        Err(e) => {
            rec.fail(rule, case, "a raster value", format!("error: {e}"));
            None
        }
    }
}

/// Releases a raster, recording a failure under `rule` on error.
pub(crate) fn release(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    id: RasterId,
) {
    if let Err(e) = r.release(id) {
        rec.fail(rule, case, "release succeeds", format!("error: {e}"));
    }
}

/// Renders `frame` onto `target`, recording a failure under `rule` if the
/// render fails or changes the target's size. Returns whether the target
/// can be inspected.
pub(crate) fn render(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    frame: &Frame,
    tile: TileSize,
    target: &mut Target,
) -> bool {
    let size = target.size();
    match r.render(frame, tile, target) {
        Ok(()) if target.size() == size => true,
        Ok(()) => {
            rec.fail(
                rule,
                case,
                format!("target size {size:?}"),
                format!("{:?}", target.size()),
            );
            false
        }
        Err(e) => {
            rec.fail(rule, case, "render succeeds", format!("error: {e}"));
            false
        }
    }
}

/// The frame that shows a raster's coverage: a `size` surface, background
/// (0, 0, 0, 0), one white instance of opacity 255 at `(dx, dy)` clipped
/// to the surface, damage over the whole surface.
pub(crate) fn coverage_frame(id: RasterId, size: SurfaceSize, dx: i32, dy: i32) -> Frame {
    let mut frame = Frame::new(size, Color::TRANSPARENT);
    frame.instances.push(Instance {
        raster: id,
        dx,
        dy,
        color: Color::WHITE,
        opacity: 255,
        clip: Rect::of_surface(size),
        group: 0,
    });
    frame
}

/// Renders the coverage of a held raster placed at `(dx, dy)` on a `size`
/// surface. Returns the coverage per pixel, row-major, or `None` after
/// recording a failure. A pixel whose four channels differ is recorded as
/// an R38 failure and read as its red channel.
pub(crate) fn observe_coverage(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    case: &str,
    id: RasterId,
    size: SurfaceSize,
    (dx, dy): (i32, i32),
) -> Option<Vec<u8>> {
    let frame = coverage_frame(id, size, dx, dy);
    let mut target = Target::new(size);
    if !render(rec, r, "R37", case, &frame, TileSize::T8, &mut target) {
        return None;
    }
    let mut mixed = 0;
    let cov = target
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            if p[1] != p[0] || p[2] != p[0] || p[3] != p[0] {
                mixed += 1;
            }
            p[0]
        })
        .collect();
    if mixed > 0 {
        rec.fail(
            "R38",
            case,
            "white over transparent: equal channels",
            format!("{mixed} pixels with unequal channels"),
        );
    }
    Some(cov)
}

/// R43, restated here so that the checks do not rely on code an
/// implementation also uses: whether pixel (x, y) is in D_T.
pub(crate) fn in_d_t(damage: &[Rect], tile: TileSize, size: SurfaceSize, x: i64, y: i64) -> bool {
    let t = i64::from(tile.pixels());
    if x < 0 || y < 0 || x >= i64::from(size.width) || y >= i64::from(size.height) {
        return false;
    }
    damage.iter().any(|r| {
        let (x0, y0, x1, y1) = (
            i64::from(r.x0),
            i64::from(r.y0),
            i64::from(r.x1),
            i64::from(r.y1),
        );
        x0 < x1
            && y0 < y1
            && x0.div_euclid(t) * t <= x
            && x < -(-x1).div_euclid(t) * t
            && y0.div_euclid(t) * t <= y
            && y < -(-y1).div_euclid(t) * t
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_matches_the_fixture_generator() {
        // The first outputs of gen_fixtures.py's Rng(1).
        let mut rng = Rng::new(1);
        assert_eq!(rng.next_u64(), 5_180_492_295_206_395_165);
        assert_eq!(rng.next_u64(), 12_380_297_144_915_551_517);
    }

    #[test]
    fn d_t_matches_example_9_6() {
        let ex = crate::fixtures::examples::example_9_6();
        for (tile, grown, count) in &ex.grown {
            let mut n = 0;
            for y in -2..14 {
                for x in -2..22 {
                    let inside = in_d_t(&ex.damage, *tile, ex.size, x, y);
                    let in_grown = grown.iter().any(|g| g.contains(x as i32, y as i32));
                    assert_eq!(inside, in_grown, "{tile:?} ({x}, {y})");
                    n += usize::from(inside);
                }
            }
            assert_eq!(n, *count, "{tile:?}");
        }
    }

    fn skipped_corpus() -> Report {
        let mut rec = Recorder::new(Check::Corpus);
        rec.skip();
        rec.finish()
    }

    #[test]
    fn assert_conforms_passes_a_skipped_check_unless_required() {
        let report = skipped_corpus();
        assert!(report.is_ok());
        assert_conforms_with(&report, false);
        let panic = std::panic::catch_unwind(|| assert_conforms_with(&report, true))
            .expect_err("a skipped check fails when required");
        let message = panic
            .downcast_ref::<String>()
            .expect("panic message is a String");
        assert!(message.contains("Corpus"), "{message}");
        assert!(message.contains(REQUIRE_CORPUS_VAR), "{message}");
        assert_conforms_with(&Report::default(), true);
    }

    #[test]
    fn check_numbers() {
        assert_eq!(Check::Preparation.number(), 1);
        assert_eq!(Check::Reuse.number(), 10);
        assert_eq!(Check::Corpus.number(), 12);
        assert_eq!(Check::Goldens.number(), 13);
        assert_eq!(Check::ClippedFrames.number(), 14);
    }
}
