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
//!
//! Check 14 (clipped frames) is also run here against deliberately wrong
//! compositors ([`ClipCompositor`]), which use `cpu` for rasters only: the
//! check must fail each, under the rules named, and pass the correct one.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Error, FillRule, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize,
    in_written_set, validate_render,
};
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

/// Check 14: frames with group clips (R47 item 11).
#[test]
fn check_14_clipped_frames() {
    let mut r = CpuRenderer::new();
    let report = conformance::check_clipped_frames(&mut r);
    assert_clean(&report, &[Check::ClippedFrames]);
}

/// The whole suite through `run_all()`, as every implementation runs it:
/// all conformance checks (1 to 12 and 14) pass, and none is skipped
/// except check 12 when the corpus is absent and `SPINEXT_REQUIRE_CORPUS`
/// is not set.
#[test]
fn whole_suite() {
    let mut r = CpuRenderer::new();
    let report = conformance::run_all(spinext_core::prepare, &mut r);
    conformance::assert_conforms(&report);
    assert_clean(&report, &Check::ALL);
}

// ------------------------------------------- check 14 against wrong compositors

/// How a [`ClipCompositor`] composites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipFault {
    /// R40 and R48 as written.
    None,
    /// Ignores every group clip: c_g = 255.
    IgnoresClips,
    /// Isolates every group, even where its factor is 255 (the rule before
    /// D-11).
    IsolatesEveryGroup,
    /// Passes through every group of opacity 255, even where its clip
    /// coverage is below 255.
    PassesThroughOpaque,
    /// Reads the clip raster's coverage at the surface pixel, without the
    /// clip's offset.
    ClipWithoutOffset,
    /// Applies the clip to each instance's coverage instead of to the
    /// group's buffer: a group's factor is its opacity, and an instance's
    /// coverage is scaled by the clip coverage of every clipped group on
    /// its chain.
    ClipPerInstance,
}

/// A raster's value and fill rule, as R31 to R33 read them.
struct Coverage {
    /// Row j's nonzero (i, cover, area), ascending i.
    rows: BTreeMap<i32, Vec<(i32, i64, i64)>>,
    rule: FillRule,
}

impl Coverage {
    fn new(value: &RasterValue, rule: FillRule) -> Self {
        let mut rows: BTreeMap<i32, Vec<(i32, i64, i64)>> = BTreeMap::new();
        for (i, j, cover, area) in value.iter() {
            rows.entry(j).or_default().push((i, cover, area));
        }
        Self { rows, rule }
    }

    /// R31 to R33: the coverage of raster pixel (i, j).
    fn at(&self, i: i64, j: i64) -> u32 {
        let Some(row) = i32::try_from(j).ok().and_then(|j| self.rows.get(&j)) else {
            return 0;
        };
        let mut v = 0i64;
        for &(i2, cover, area) in row {
            let i2 = i64::from(i2);
            if i2 <= i {
                v += 64 * cover;
            }
            if i2 == i {
                v -= area;
            }
        }
        let v = match self.rule {
            FillRule::NonZero => v.unsigned_abs().min(2048),
            FillRule::EvenOdd => {
                let m = v.unsigned_abs() % 4096;
                if m > 2048 { 4096 - m } else { m }
            }
        };
        ((255 * v + 1024) / 2048) as u32
    }
}

/// R4.
fn div255(v: u32) -> u32 {
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// R39.
fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    std::array::from_fn(|c| {
        (u32::from(src[c]) + div255(u32::from(dst[c]) * (255 - u32::from(src[3])))) as u8
    })
}

/// A renderer whose rasters are `cpu`'s and whose compositing is its own:
/// R40 and R48 pixel by pixel on the pixels of D_T, with the fault given.
/// Validation is `spinext-core`'s.
struct ClipCompositor {
    fault: ClipFault,
    cpu: CpuRenderer,
    rasters: BTreeMap<RasterId, Coverage>,
}

impl ClipCompositor {
    fn new(fault: ClipFault) -> Self {
        Self {
            fault,
            cpu: CpuRenderer::new(),
            rasters: BTreeMap::new(),
        }
    }

    /// The clip coverage of group `g` at surface pixel (x, y).
    fn clip_coverage(&self, f: &Frame, g: u32, x: i64, y: i64) -> u32 {
        let group = f.group(g).expect("validated");
        match group.clip {
            None => 255,
            Some(_) if self.fault == ClipFault::IgnoresClips => 255,
            Some(clip) if self.fault == ClipFault::ClipWithoutOffset => {
                self.rasters[&clip.raster].at(x, y)
            }
            Some(clip) => {
                self.rasters[&clip.raster].at(x - i64::from(clip.dx), y - i64::from(clip.dy))
            }
        }
    }

    /// Group g's factor at (x, y), and whether it is isolated there.
    fn factor(&self, f: &Frame, g: u32, x: i64, y: i64) -> (u32, bool) {
        let o = u32::from(f.group(g).expect("validated").opacity);
        let fg = match self.fault {
            ClipFault::ClipPerInstance => o,
            ClipFault::PassesThroughOpaque if o == 255 => 255,
            _ => div255(self.clip_coverage(f, g, x, y) * o),
        };
        let isolated = fg < 255 || self.fault == ClipFault::IsolatesEveryGroup;
        (fg, isolated)
    }

    /// F(x, y) by R40's stack procedure, with the fault.
    fn pixel(&self, f: &Frame, x: i64, y: i64) -> [u8; 4] {
        let mut stack = vec![f.background.to_bytes()];
        // The open groups: (group, factor, isolated).
        let mut open: Vec<(u32, u32, bool)> = Vec::new();
        let close = |stack: &mut Vec<[u8; 4]>, fg: u32, isolated: bool| {
            if isolated {
                let t = stack.pop().expect("an isolated group pushed a level");
                let t = t.map(|c| div255(u32::from(c) * fg) as u8);
                let top = stack.last_mut().expect("the root stays");
                *top = over(t, *top);
            }
        };
        for k in &f.instances {
            let chain = f.chain(k.group);
            while !chain.starts_with(&open.iter().map(|o| o.0).collect::<Vec<_>>()) {
                let (_, fg, iso) = open.pop().expect("an open group");
                close(&mut stack, fg, iso);
            }
            while open.len() < chain.len() {
                let g = chain[open.len()];
                let (fg, iso) = self.factor(f, g, x, y);
                if iso {
                    stack.push([0; 4]);
                }
                open.push((g, fg, iso));
            }
            let inside = i64::from(k.clip.x0) <= x
                && x < i64::from(k.clip.x1)
                && i64::from(k.clip.y0) <= y
                && y < i64::from(k.clip.y1);
            let mut cov = if inside {
                self.rasters[&k.raster].at(x - i64::from(k.dx), y - i64::from(k.dy))
            } else {
                0
            };
            if self.fault == ClipFault::ClipPerInstance {
                for &g in &chain {
                    cov = div255(cov * self.clip_coverage(f, g, x, y));
                }
            }
            let s = div255(cov * u32::from(k.opacity));
            let src = k.color.to_bytes().map(|c| div255(u32::from(c) * s) as u8);
            let top = stack.last_mut().expect("the root stays");
            *top = over(src, *top);
        }
        while let Some((_, fg, iso)) = open.pop() {
            close(&mut stack, fg, iso);
        }
        stack[0]
    }
}

impl Renderer for ClipCompositor {
    fn name(&self) -> &str {
        "clip-compositor"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = self.cpu.rasterize(fill)?;
        let value = self.cpu.raster_value(id)?;
        self.rasters.insert(id, Coverage::new(&value, fill.rule));
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.cpu.release(raster)?;
        self.rasters.remove(&raster);
        Ok(())
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.cpu.raster_value(raster)
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))?;
        let size = frame.size;
        for y in 0..size.height {
            for x in 0..size.width {
                if in_written_set(&frame.damage, tile, size, x as i32, y as i32) {
                    let p = self.pixel(frame, x.into(), y.into());
                    target.set_pixel(x, y, spinext_core::Color::from_bytes(p));
                }
            }
        }
        Ok(())
    }
}

/// Runs check 14 against a [`ClipCompositor`] with `fault` and returns the
/// rules its failures name.
fn clip_rules(fault: ClipFault) -> (Report, BTreeSet<&'static str>) {
    let mut r = ClipCompositor::new(fault);
    let report = conformance::check_clipped_frames(&mut r);
    assert!(r.rasters.is_empty(), "{fault:?}: rasters still held");
    let rules = report
        .failures_of(Check::ClippedFrames)
        .map(|f| f.rule)
        .collect();
    (report, rules)
}

/// Requires check 14 to fail against `fault` under every rule in `must`
/// and under no rule outside `may` (which includes `must`).
#[track_caller]
fn assert_clip_check_fails(fault: ClipFault, must: &[&str], may: &[&str]) {
    let (report, rules) = clip_rules(fault);
    let summary = report.summary(Check::ClippedFrames).expect("check ran");
    assert!(summary.failures > 0, "{fault:?}: no failure\n{report}");
    for rule in must {
        assert!(
            rules.contains(rule),
            "{fault:?}: no {rule} in {rules:?}\n{report}"
        );
    }
    for rule in &rules {
        assert!(
            must.contains(rule) || may.contains(rule),
            "{fault:?}: unexpected rule {rule}\n{report}"
        );
    }
}

#[test]
fn check_14_passes_a_correct_compositor() {
    let (report, rules) = clip_rules(ClipFault::None);
    assert!(rules.is_empty(), "{report}");
    assert_clean(&report, &[Check::ClippedFrames]);
}

#[test]
fn check_14_fails_a_compositor_that_ignores_clips() {
    assert_clip_check_fails(ClipFault::IgnoresClips, &["R48", "R44", "P5"], &[]);
}

#[test]
fn check_14_fails_a_compositor_that_isolates_every_group() {
    assert_clip_check_fails(ClipFault::IsolatesEveryGroup, &["R48", "R44", "P6"], &[]);
}

#[test]
fn check_14_fails_a_compositor_that_passes_through_every_opaque_group() {
    assert_clip_check_fails(ClipFault::PassesThroughOpaque, &["R48", "R44", "P5"], &[]);
}

#[test]
fn check_14_fails_a_compositor_that_drops_the_clip_offset() {
    assert_clip_check_fails(ClipFault::ClipWithoutOffset, &["R48", "P5"], &["R44"]);
}

#[test]
fn check_14_fails_a_compositor_that_clips_instances_one_by_one() {
    assert_clip_check_fails(ClipFault::ClipPerInstance, &["R48", "R44"], &[]);
}
